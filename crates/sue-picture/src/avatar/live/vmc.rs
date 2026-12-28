//! A VMC performer sends OSC messages, often spread over several datagrams.
//! Use local arrival time. The caller owns the connection and any calibration.
//! <https://protocol.vmc.info/english.html>
//! <https://opensoundcontrol.stanford.edu/spec-1_0.html>

use std::time::Duration;
use sue_core::clock::Instant;

#[cfg(test)]
mod tests;

const STALE: Duration = Duration::from_millis(600);
const MAX_PACKET: usize = 65_507;
const MAX_BUNDLES: usize = 8;

type Signal<T> = Option<(Instant, T)>;

fn fresh(at: Instant, now: Instant) -> bool {
    now.checked_duration_since(at)
        .is_some_and(|age| age < STALE)
}

fn live<T>(signal: Signal<T>, now: Instant) -> Option<T> {
    signal.and_then(|(at, value)| fresh(at, now).then_some(value))
}

/// One active performer. Only valid bones, expressions or tracking loss
/// can reserve the current peer. An OSC clock or unrelated traffic is not
/// evidence of tracking. A new sender must supply all its own values.
#[derive(Default)]
pub(super) struct Source {
    owner: Option<std::net::SocketAddr>,
    tracker: Tracker,
}

impl Source {
    pub(super) fn ingest(&mut self, peer: std::net::SocketAddr, bytes: &[u8], now: Instant) {
        if self.tracker.accepted.is_none_or(|at| !fresh(at, now)) {
            self.tracker = Tracker::default();
            self.owner = None;
        }
        if self.owner.is_some_and(|owner| owner != peer) {
            if self.tracker.unavailable {
                let mut next = Tracker::default();
                next.ingest(bytes, now);
                if next.accepted.is_some() && !next.unavailable {
                    self.owner = Some(peer);
                    self.tracker = next;
                }
            }
            return;
        }
        self.tracker.ingest(bytes, now);
        if self.tracker.accepted.is_some() {
            self.owner = Some(peer);
        }
    }

    pub(super) fn sample(&self, now: Instant) -> Option<[Option<f32>; 15]> {
        self.tracker.sample(now)
    }
}

/// One performer. Reset on switching senders. All storage is fixed size.
#[derive(Clone, Debug, Default)]
pub(super) struct Tracker {
    unavailable: bool,
    accepted: Option<Instant>,
    head: [Signal<[f32; 4]>; 2],
    eyes: [Signal<[f32; 3]>; 2],
    torso: [Signal<f32>; 3],
    face: Signal<[Option<f32>; 8]>,
    pending_at: Option<Instant>,
    pending: Blends,
}

impl Tracker {
    /// True for fresh pose data or an explicit loss of an active signal.
    /// Pending blend weights become visible only on Blend/Apply.
    pub(super) fn ingest(&mut self, bytes: &[u8], now: Instant) -> bool {
        if bytes.len() > MAX_PACKET {
            return false;
        }
        // Commit the whole datagram or none. A malformed trailing element
        // must not publish (or leave pending) an earlier partial pose.
        let mut next = self.clone();
        let Some(output) = next.packet(bytes, now, 0) else {
            return false;
        };
        *self = next;
        output
    }

    /// Values follow avatar Channel order. An absent channel stays distinct
    /// from a real zero even after centering. A fresh jaw cannot keep an old
    /// head angle alive or switch off blinking for a head-only sender.
    pub(super) fn sample(&self, now: Instant) -> Option<[Option<f32>; 15]> {
        let mut pose = [None; 15];
        if let Some(head) = self
            .head
            .into_iter()
            .filter_map(|bone| live(bone, now))
            .reduce(product)
        {
            pose[..3].copy_from_slice(&angles(head)?.map(Some));
        }
        if let Some(face) = live(self.face, now) {
            pose[3..11].copy_from_slice(&face);
        }
        // Some VRMs rotate the eyes but send zero for all Look weights.
        let mut gaze = [0.; 2];
        let mut count = 0.;
        for eye in self.eyes.into_iter().filter_map(|eye| live(eye, now)) {
            gaze[0] += eye[0];
            gaze[1] += eye[1];
            count += 1.;
        }
        if count > 0. {
            for i in 0..2 {
                if pose[i + 3].unwrap_or_default() == 0. {
                    pose[i + 3] = Some((gaze[i] / (30. * count)).clamp(-1., 1.));
                }
            }
        }
        // Approximate lean from the local spine, chest and upper chest
        // tilts. Thirty degrees across the chain gives full deflection.
        pose[11] = self
            .torso
            .into_iter()
            .filter_map(|bone| live(bone, now))
            .reduce(|a, b| a + b)
            .map(|sum| (sum / 30.).clamp(-1., 1.));
        pose.iter().any(Option::is_some).then_some(pose)
    }

    fn packet(&mut self, bytes: &[u8], now: Instant, depth: usize) -> Option<bool> {
        if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
            return None;
        }
        let Some(mut rest) = bytes.strip_prefix(b"#bundle\0") else {
            return self.message(bytes, now);
        };
        if depth >= MAX_BUNDLES {
            return None;
        }
        take(&mut rest, 8)?; // time tag
        let mut output = false;
        while !rest.is_empty() {
            let len = usize::try_from(integer(&mut rest)?).ok()?;
            output |= self.packet(take(&mut rest, len)?, now, depth + 1)?;
        }
        Some(output)
    }

    fn message(&mut self, mut data: &[u8], now: Instant) -> Option<bool> {
        let address = string(&mut data)?.strip_prefix('/')?;
        let tags = string(&mut data)?.strip_prefix(',')?;
        let mut output = false;
        let used = match address {
            "VMC/Ext/OK" if tags.starts_with('i') => {
                let loaded = integer(&mut data)?;
                let (tracking, used) = if tags.starts_with("iiii") {
                    take(&mut data, 8)?; // calibration state and mode
                    (integer(&mut data)?, 4)
                } else {
                    (1, 1)
                };
                if !matches!(loaded, 0 | 1) || !matches!(tracking, 0 | 1) {
                    return None;
                }
                if loaded == 0 || tracking == 0 {
                    output = self.sample(now).is_some();
                    *self = Self {
                        unavailable: true,
                        accepted: Some(now),
                        ..Self::default()
                    };
                } else {
                    self.unavailable = false;
                }
                used
            }
            "VMC/Ext/Bone/Pos" if !self.unavailable && tags.starts_with("sfffffff") => {
                let name = string(&mut data)?;
                for _ in 0..3 {
                    float(&mut data)?; // local position
                }
                let q = [
                    float(&mut data)?,
                    float(&mut data)?,
                    float(&mut data)?,
                    float(&mut data)?,
                ];
                output = self.bone(name, q, now)?;
                8
            }
            "VMC/Ext/Blend/Val" if !self.unavailable && tags.starts_with("sf") => {
                let name = string(&mut data)?;
                let value = float(&mut data)?;
                if self.pending_at.is_none_or(|at| !fresh(at, now)) {
                    self.pending = Blends::default();
                    self.pending_at = None;
                }
                if self.pending.set(name, value.clamp(0., 1.)) {
                    self.pending_at.get_or_insert(now);
                    self.accepted = Some(now);
                }
                2
            }
            "VMC/Ext/Blend/Apply" => {
                if let Some(at) = self.pending_at.take().filter(|&at| fresh(at, now)) {
                    self.face = Some((at, self.pending.values()));
                    self.accepted = Some(now);
                    output = true;
                }
                0
            }
            _ => 0,
        };
        // VMC permits new addresses and trailing arguments. Still validate
        // the OSC framing, including the unused portion of this message.
        skip(data, &tags.as_bytes()[used..])?;
        Some(output)
    }

    fn bone(&mut self, name: &str, q: [f32; 4], now: Instant) -> Option<bool> {
        match name {
            "Head" | "Neck" => self.head[usize::from(name == "Head")] = Some((now, normalized(q)?)),
            "LeftEye" | "RightEye" => {
                self.eyes[usize::from(name == "RightEye")] = Some((now, angles(q)?));
            }
            "Spine" | "Chest" | "UpperChest" => {
                let index = match name {
                    "Spine" => 0,
                    "Chest" => 1,
                    _ => 2,
                };
                self.torso[index] = Some((now, angles(q)?[2]));
            }
            _ => return Some(false),
        }
        self.accepted = Some(now);
        Some(true)
    }
}

// VMC sends local transforms. A sender can split the same turn between
// Neck and Head. Compose their unit quaternions before taking Euler angles.
fn normalized(q: [f32; 4]) -> Option<[f32; 4]> {
    let sq = q.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>();
    (sq.is_finite() && sq >= 1e-12).then(|| q.map(|v| (f64::from(v) / sq.sqrt()) as f32))
}

fn product([x, y, z, w]: [f32; 4], [a, b, c, d]: [f32; 4]) -> [f32; 4] {
    [
        w * a + x * d + y * c - z * b,
        w * b - x * c + y * d + z * a,
        w * c + x * b - y * a + z * d,
        w * d - x * a - y * b - z * c,
    ]
}

// Unity local Z, X, Y rotations, zero at rest. A +Z-facing model seen
// from the front turns toward screen left for positive Unity yaw.
// <https://docs.unity3d.com/ScriptReference/Quaternion.Euler.html>
fn angles(q: [f32; 4]) -> Option<[f32; 3]> {
    let [x, y, z, w] = q.map(f64::from);
    let norm = x * x + y * y + z * z + w * w;
    if !norm.is_finite() || norm < 1e-12 {
        return None;
    }
    let sin_pitch = (2. * (w * x - y * z) / norm).clamp(-1., 1.);
    let (yaw, roll) = if sin_pitch.abs() > 1. - 1e-10 {
        // At a vertical gaze only the combined yaw/roll is observable.
        (
            (2. * (w * y - x * z)).atan2(norm - 2. * (y * y + z * z)),
            0.,
        )
    } else {
        (
            (2. * (w * y + x * z)).atan2(norm - 2. * (x * x + y * y)),
            (2. * (w * z + x * y)).atan2(norm - 2. * (x * x + z * z)),
        )
    };
    Some([-yaw, sin_pitch.asin(), roll].map(|a| a.to_degrees() as f32))
}

// Keep separate weights until Apply so repeated updates replace their own
// value, while inactive VRM presets cannot cancel ARKit expressions.
#[derive(Clone, Debug, Default)]
struct Blends {
    right: [Option<f32>; 3],
    left: [Option<f32>; 3],
    down: [Option<f32>; 3],
    up: [Option<f32>; 3],
    blink: [Option<f32>; 5],
    brow: [Option<f32>; 7],
    smile: [Option<f32>; 4],
    mouth: [Option<f32>; 6],
}

impl Blends {
    fn set(&mut self, name: &str, value: f32) -> bool {
        let mut key = [0; 32];
        if name.len() > key.len() {
            return false;
        }
        let mut n = 0;
        for b in name.bytes() {
            if !matches!(b, b'_' | b'-' | b'.' | b' ') {
                key[n] = b.to_ascii_lowercase();
                n += 1;
            }
        }
        // VMC and ARKit label the performer's left/right. Sue names
        // the viewer's left/right. Inward gaze points toward the nose.
        let slot = match &key[..n] {
            b"lookleft" => &mut self.right[0],
            b"eyelookoutleft" | b"eyelookoutl" => &mut self.right[1],
            b"eyelookinright" | b"eyelookinr" => &mut self.right[2],
            b"lookright" => &mut self.left[0],
            b"eyelookoutright" | b"eyelookoutr" => &mut self.left[1],
            b"eyelookinleft" | b"eyelookinl" => &mut self.left[2],
            b"lookup" => &mut self.up[0],
            b"eyelookupleft" | b"eyelookupl" => &mut self.up[1],
            b"eyelookupright" | b"eyelookupr" => &mut self.up[2],
            b"lookdown" => &mut self.down[0],
            b"eyelookdownleft" | b"eyelookdownl" => &mut self.down[1],
            b"eyelookdownright" | b"eyelookdownr" => &mut self.down[2],
            b"blink" => &mut self.blink[0],
            b"blinkr" | b"blinkright" => &mut self.blink[1],
            b"blinkl" | b"blinkleft" => &mut self.blink[2],
            b"eyeblinkr" | b"eyeblinkright" => &mut self.blink[3],
            b"eyeblinkl" | b"eyeblinkleft" => &mut self.blink[4],
            b"browinnerup" => &mut self.brow[0],
            b"browsup" | b"browup" => &mut self.brow[5],
            b"browsdown" | b"browdown" => &mut self.brow[6],
            b"browouterupright" | b"browouterupr" | b"browupright" => &mut self.brow[1],
            b"browouterupleft" | b"browouterupl" | b"browupleft" => &mut self.brow[2],
            b"browdownright" | b"browdownr" => &mut self.brow[3],
            b"browdownleft" | b"browdownl" => &mut self.brow[4],
            b"joy" | b"happy" | b"smile" => &mut self.smile[0],
            b"fun" | b"relaxed" => &mut self.smile[1],
            b"mouthsmileleft" | b"mouthsmilel" => &mut self.smile[2],
            b"mouthsmileright" | b"mouthsmiler" => &mut self.smile[3],
            b"a" | b"aa" => &mut self.mouth[0],
            b"i" | b"ih" => &mut self.mouth[1],
            b"u" | b"ou" => &mut self.mouth[2],
            b"e" | b"ee" => &mut self.mouth[3],
            b"o" | b"oh" => &mut self.mouth[4],
            b"jawopen" | b"mouthopen" => &mut self.mouth[5],
            b"neutral" => return true,
            _ => return false,
        };
        *slot = Some(value);
        true
    }

    fn values(&self) -> [Option<f32>; 8] {
        let peak = |a: &[Option<f32>]| a.iter().copied().flatten().reduce(f32::max);
        let difference = |a: Option<f32>, b: Option<f32>| {
            a.or(b)
                .map(|_| a.unwrap_or_default() - b.unwrap_or_default())
        };
        let [both, l, r, eye_l, eye_r] = self.blink;
        let [inner, up_l, up_r, down_l, down_r, up, down] = self.brow;
        [
            difference(peak(&self.right), peak(&self.left)),
            difference(peak(&self.down), peak(&self.up)),
            peak(&[both, l, eye_l]),
            peak(&[both, r, eye_r]),
            difference(peak(&[inner, up_l, up]), peak(&[down_l, down])),
            difference(peak(&[inner, up_r, up]), peak(&[down_r, down])),
            peak(&self.smile),
            peak(&self.mouth),
        ]
    }
}

fn take<'a>(data: &mut &'a [u8], size: usize) -> Option<&'a [u8]> {
    let (head, rest) = data.split_at_checked(size)?;
    *data = rest;
    Some(head)
}

fn integer(data: &mut &[u8]) -> Option<i32> {
    Some(i32::from_be_bytes(take(data, 4)?.try_into().ok()?))
}

fn float(data: &mut &[u8]) -> Option<f32> {
    let value = f32::from_be_bytes(take(data, 4)?.try_into().ok()?);
    value.is_finite().then_some(value)
}

fn padded<'a>(data: &mut &'a [u8], size: usize) -> Option<&'a [u8]> {
    let bytes = take(data, size)?;
    let zeros = take(data, size.next_multiple_of(4) - size)?;
    zeros.iter().all(|&b| b == 0).then_some(bytes)
}

fn string<'a>(data: &mut &'a [u8]) -> Option<&'a str> {
    let n = data.iter().position(|&b| b == 0)?;
    let bytes = padded(data, n + 1)?;
    std::str::from_utf8(&bytes[..n]).ok()
}

fn skip(mut data: &[u8], tags: &[u8]) -> Option<()> {
    let mut arrays = 0usize;
    for &tag in tags {
        match tag {
            b'i' | b'f' | b'c' | b'r' | b'm' => {
                take(&mut data, 4)?;
            }
            b'd' | b'h' | b't' => {
                take(&mut data, 8)?;
            }
            b's' | b'S' => {
                string(&mut data)?;
            }
            b'b' => {
                let n = usize::try_from(integer(&mut data)?).ok()?;
                padded(&mut data, n)?;
            }
            b'T' | b'F' | b'N' | b'I' => {}
            b'[' => arrays += 1,
            b']' => arrays = arrays.checked_sub(1)?,
            _ => return None,
        }
    }
    (data.is_empty() && arrays == 0).then_some(())
}
