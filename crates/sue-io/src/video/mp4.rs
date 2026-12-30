//! An MP4 around pictures and sound somebody else encoded: the packets of
//! a browser's H.264 and AAC encoders.

use super::mov::{Mp4Track, Sizes, Track, movie_header, put16, put32, track};
use super::{MovieError, MovieSettings, mp4_wrap};

#[cfg(test)]
mod tests;

/// Sample frames of an AAC packet.
const BLOCK: u64 = 1024;
/// The file type box: H.264 in an MP4 any player reads.
const TYPE: [u8; 32] = *b"\0\0\0\x20ftypisom\0\0\x02\0isomiso2avc1mp41";

fn too_long() -> MovieError {
    MovieError::Encoder("4 GB".to_owned())
}

/// How a player finds its way in the packets.
#[derive(Clone, Debug, Default)]
pub struct PacketHeads {
    /// The pictures' decoder configuration (an `avcC` record).
    pub picture: Vec<u8>,
    /// The sound's (an AudioSpecificConfig).
    pub sound: Vec<u8>,
    /// Sample frames the sound's packets have before the first one that
    /// belongs to the movie.
    pub lead: u32,
}

/// An MP4 being put together from packets.
#[derive(Debug)]
pub struct Mp4Packets {
    settings: MovieSettings,
    /// Every packet, one after another.
    data: Vec<u8>,
    /// Where each picture is, its size, the frame it shows and whether it
    /// stands on its own, in the order they are decoded.
    pictures: Vec<(u32, u32, u32, bool)>,
    /// Where each packet of sound is and its size.
    sounds: Vec<(u32, u32)>,
}

impl Mp4Packets {
    /// Begins a movie of encoded pictures as large as `settings` say.
    #[must_use]
    pub fn new(settings: MovieSettings) -> Self {
        Self {
            settings,
            data: Vec::new(),
            pictures: Vec::new(),
            sounds: Vec::new(),
        }
    }

    fn keep(&mut self, packet: &[u8]) -> Result<(u32, u32), MovieError> {
        let at = u32::try_from(self.data.len()).map_err(|_| too_long())?;
        self.data.extend_from_slice(packet);
        Ok((at, packet.len() as u32))
    }

    /// Adds the next picture an encoder gave: the one of `frame`, which
    /// others may need unless it is `alone`.
    ///
    /// # Errors
    /// A file larger than an MP4's short index reaches.
    pub fn push_picture(
        &mut self,
        packet: &[u8],
        frame: u32,
        alone: bool,
    ) -> Result<(), MovieError> {
        let (at, size) = self.keep(packet)?;
        self.pictures.push((at, size, frame, alone));
        Ok(())
    }

    /// Adds the next packet of sound.
    ///
    /// # Errors
    /// As [`Self::push_picture`].
    pub fn push_sound(&mut self, packet: &[u8]) -> Result<(), MovieError> {
        let place = self.keep(packet)?;
        self.sounds.push(place);
        Ok(())
    }

    /// The whole file, its index first. Packets of sound past the end of
    /// the pictures are left out of it.
    ///
    /// # Errors
    /// No pictures, one missing or twice, too little sound, or a file
    /// larger than a short index reaches.
    pub fn finish(mut self, heads: &PacketHeads) -> Result<Vec<u8>, MovieError> {
        let count = self.pictures.len();
        if count == 0 {
            return Err(MovieError::NoFrames);
        }
        let mut seen = vec![false; count];
        for (_, _, frame, _) in &self.pictures {
            match seen.get_mut(*frame as usize) {
                Some(seen) if !*seen => *seen = true,
                _ => return Err(MovieError::Encoder("a picture is missing".to_owned())),
            }
        }
        let samples = self.settings.sound_frames(count);
        if self.settings.sound.is_some() {
            let packets = (u64::from(heads.lead) + samples).div_ceil(BLOCK) as usize;
            if self.sounds.len() < packets {
                return Err(MovieError::BadSound);
            }
            self.sounds.truncate(packets);
        }
        // The index has the same size wherever the packets begin.
        let begin = TYPE.len() + self.index(heads, samples, 0)?.len() + 8;
        let whole = u32::try_from(begin + self.data.len()).map_err(|_| too_long())?;
        let index = self.index(heads, samples, begin as u64)?;
        let mut file = Vec::with_capacity(whole as usize);
        file.extend_from_slice(&TYPE);
        file.extend(index);
        put32(&mut file, &[self.data.len() as u32 + 8]);
        file.extend_from_slice(b"mdat");
        file.append(&mut self.data);
        Ok(file)
    }

    /// The `moov` box for packets that begin at `begin`.
    fn index(&self, heads: &PacketHeads, samples: u64, begin: u64) -> Result<Vec<u8>, MovieError> {
        let (ticks, step) = self.settings.clock();
        let count = self.pictures.len() as u32;
        let long = count.checked_mul(step).ok_or(MovieError::BadRate)?;
        let mut body = movie_header(ticks, long, 2 + u32::from(!self.sounds.is_empty()));
        // A picture decoded after one it is shown before: all are shown
        // that much later, and the movie begins there.
        let late =
            |(at, picture): (usize, &(u32, u32, u32, bool))| at as i64 - i64::from(picture.2);
        let most = self.pictures.iter().enumerate().map(late).max();
        let most = most.unwrap_or(0).max(0);
        let shifts = self
            .pictures
            .iter()
            .enumerate()
            .map(|picture| (most - late(picture)) as u32 * step)
            .collect();
        let place = |at: u32| (begin + u64::from(at), 1);
        body.extend(track(
            &Track {
                number: 1,
                length: long,
                size: self.settings.encoded_size(super::MovieFormat::Mp4H264),
                ticks,
                media_length: long,
                description: self.picture_description(&heads.picture),
                times: vec![(count, step)],
                sound: false,
                mp4: Some(Mp4Track {
                    begin: most as u32 * step,
                    shifts: if most > 0 { shifts } else { Vec::new() },
                    alone: (1_u32..)
                        .zip(&self.pictures)
                        .filter_map(|(number, picture)| picture.3.then_some(number))
                        .collect(),
                }),
            },
            &self
                .pictures
                .iter()
                .map(|picture| place(picture.0))
                .collect::<Vec<_>>(),
            Sizes::Each(self.pictures.iter().map(|picture| picture.1).collect()),
        ));
        if let Some(sound) = self.settings.sound {
            let end =
                u32::try_from(u64::from(heads.lead) + samples).map_err(|_| MovieError::BadSound)?;
            let packets = self.sounds.len() as u32;
            let last = end - (packets - 1) * BLOCK as u32;
            let mut times = vec![(packets - 1, BLOCK as u32), (1, last)];
            times.retain(|(count, _)| *count > 0);
            body.extend(track(
                &Track {
                    number: 2,
                    length: (samples * u64::from(ticks)).div_ceil(u64::from(sound.rate)) as u32,
                    size: (0, 0),
                    ticks: sound.rate,
                    media_length: end,
                    description: sound_description(sound.rate, sound.channels, &heads.sound),
                    times,
                    sound: true,
                    mp4: Some(Mp4Track {
                        begin: heads.lead,
                        shifts: Vec::new(),
                        alone: Vec::new(),
                    }),
                },
                &self
                    .sounds
                    .iter()
                    .map(|sound| place(sound.0))
                    .collect::<Vec<_>>(),
                Sizes::Each(self.sounds.iter().map(|sound| sound.1).collect()),
            ));
        }
        Ok(mp4_wrap(b"moov", &body))
    }

    fn picture_description(&self, config: &[u8]) -> Vec<u8> {
        let (width, height) = self.settings.encoded_size(super::MovieFormat::Mp4H264);
        let mut body = vec![0; 6];
        put16(&mut body, &[1]);
        body.extend_from_slice(&[0; 16]);
        put16(&mut body, &[width as u16, height as u16]);
        put32(&mut body, &[72 << 16, 72 << 16, 0]);
        put16(&mut body, &[1]);
        body.extend_from_slice(&[0; 32]);
        put16(&mut body, &[24, u16::MAX]);
        body.extend(mp4_wrap(b"avcC", config));
        // BT.709 colours, curve and matrix, limited range.
        body.extend(mp4_wrap(b"colr", b"nclx\0\x01\0\x01\0\x01\0"));
        body.extend(mp4_wrap(b"pasp", &[0, 0, 0, 1, 0, 0, 0, 1]));
        mp4_wrap(b"avc1", &body)
    }
}

/// Stereo or mono AAC-LC.
fn sound_description(rate: u32, channels: u16, config: &[u8]) -> Vec<u8> {
    /// A descriptor: its kind, its length, what it holds.
    fn part(kind: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![kind, body.len() as u8];
        out.extend_from_slice(body);
        out
    }
    let mut body = vec![0; 6];
    put16(&mut body, &[1, 0, 0, 0, 0, channels, 16, 0, 0]);
    put32(&mut body, &[rate << 16]);
    // MPEG-4 sound, a buffer of 8 KB, no promise about the bit rate.
    let mut decoder = vec![0x40, 0x15, 0, 0x20, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    decoder.extend(part(5, config));
    let mut stream = vec![0, 2, 0];
    stream.extend(part(4, &decoder));
    stream.extend(part(6, &[2]));
    let mut about = vec![0; 4];
    about.extend(part(3, &stream));
    body.extend(mp4_wrap(b"esds", &about));
    mp4_wrap(b"mp4a", &body)
}
