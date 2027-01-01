// A movie with the browser's own encoders (WebCodecs). Sue draws the
// pictures, mixes the sound and writes the file (movie.rs). This hands both
// to the encoders and gives the packets back.

const RATE = 48000, BLOCK = 1024, KEPT = 24;

function fault(code) {
  return Object.assign(new Error(code), {code});
}

// Lets the page draw and take input. A message, because the timers of a
// hidden page run once a second.
const post = new MessageChannel();
const turns = [];
post.port1.onmessage = () => turns.shift()?.();
function turn() {
  return new Promise(done => {
    turns.push(done);
    post.port2.postMessage(0);
  });
}

// A codec tells its trouble to a callback, not to whoever waits for it.
class Watch {
  stop = error => {
    this.error ??= error;
    this.fail?.(this.error);
  };

  async wait(promise) {
    let timer;
    const trouble = new Promise((_, fail) => {
      this.fail = fail;
      if (this.error) fail(this.error);
      timer = setTimeout(() => fail(fault("timeout")), 30000);
    });
    try {
      return await Promise.race([promise, trouble]);
    } finally {
      clearTimeout(timer);
      this.fail = null;
    }
  }
}

function sounds(data, at) {
  return new AudioData({
    format: "f32", data, sampleRate: RATE, numberOfChannels: 2,
    numberOfFrames: data.length / 2, timestamp: Math.round(at * 1e6 / RATE),
  });
}

// H.264 levels: the number, then the most blocks of 16 by 16 pixels a
// picture and a second may have.
const LEVELS = [
  ["1F", 3600, 108000], ["20", 5120, 216000], ["28", 8192, 245760], ["2A", 8704, 522240],
  ["32", 22080, 589824], ["33", 36864, 983040], ["34", 36864, 2073600],
];

// The best kind of H.264 this browser makes at that size, or nothing.
async function picture(width, height, framerate, bitrate) {
  const blocks = Math.ceil(width / 16) * Math.ceil(height / 16);
  const level = LEVELS.find(([, size, speed]) => blocks <= size && blocks * framerate <= speed);
  for (const profile of level ? ["6400", "4D00", "42E0"] : []) {
    const config = {
      codec: "avc1." + profile + level[0], width, height, framerate, bitrate,
      avc: {format: "avc"}, latencyMode: "quality",
    };
    const {supported} = await VideoEncoder.isConfigSupported(config).catch(() => ({}));
    if (supported) return config;
  }
}

const voice = {
  codec: "mp4a.40.2", sampleRate: RATE, numberOfChannels: 2, bitrate: 192000,
  aac: {format: "aac"},
};

// Two short noises, different ones, with silence around them.
const PLACES = [BLOCK + 251, 4 * BLOCK + 107];
function noise(seed) {
  const wave = new Float32Array(192);
  for (let i = 0; i < wave.length; i += 3) {
    seed = (Math.imul(1664525, seed) + 1013904223) >>> 0;
    wave.fill(seed > 0x7fffffff ? 0.55 : -0.55, i, i + 3);
  }
  return wave;
}

// How many samples the AAC encoder puts before the first one it is given.
// It does not say, so the noises are encoded, decoded and looked for.
let lead;
async function measure() {
  const watch = new Watch(), packets = [], heard = [];
  let about;
  const encoder = new AudioEncoder({
    output: (packet, more) => {
      packets.push(packet);
      about ??= more?.decoderConfig;
    },
    error: watch.stop,
  });
  const decoder = new AudioDecoder({
    output: data => {
      const left = new Float32Array(data.numberOfFrames);
      data.copyTo(left, {format: "f32-planar", planeIndex: 0});
      heard.push(...left);
      data.close();
    },
    error: watch.stop,
  });
  try {
    const wave = new Float32Array(10 * BLOCK * 2);
    PLACES.forEach((at, seed) => noise(seed + 17).forEach((value, i) =>
      wave.fill(value, (at + i) * 2, (at + i) * 2 + 2)));
    encoder.configure(voice);
    encoder.encode(sounds(wave, 0));
    await watch.wait(encoder.flush());
    decoder.configure(about);
    packets.forEach(packet => decoder.decode(packet));
    await watch.wait(decoder.flush());
  } finally {
    if (encoder.state !== "closed") encoder.close();
    if (decoder.state !== "closed") decoder.close();
  }
  // A decoder may leave some of the silence out by itself.
  const left = packets.length * BLOCK - heard.length;
  const found = PLACES.map((at, seed) => {
    const wave = noise(seed + 17);
    let best = 0, place = -1;
    for (let start = 0; start + wave.length <= heard.length; start++) {
      const score = wave.reduce((sum, value, i) => sum + value * heard[start + i], 0);
      if (score > best) [best, place] = [score, start];
    }
    return best > 20 ? place - at + left : -1;
  });
  if (found[0] < 0 || found[0] !== found[1]) throw fault("sound");
  return found[0];
}

class Movie {
  packets = [];
  watch = new Watch();
  frames = 0;
  shown = 0;
  heard = 0;

  constructor(config, sound) {
    this.config = config;
    this.pictures = new VideoEncoder({
      output: (packet, more) => {
        this.avcc ??= more?.decoderConfig?.description;
        this.shown++;
        this.keep(packet, false);
      },
      error: this.watch.stop,
    });
    this.pictures.configure(config);
    if (!sound) return;
    this.sounds = new AudioEncoder({
      output: (packet, more) => {
        this.asc ??= more?.decoderConfig?.description;
        this.keep(packet, true);
      },
      error: this.watch.stop,
    });
    this.sounds.configure(voice);
    // Some encoders swallow the very first samples: they get silence.
    this.hear(new Float32Array(BLOCK * 2));
  }

  keep(packet, sound) {
    const data = new Uint8Array(packet.byteLength);
    packet.copyTo(data);
    this.packets.push([sound, packet.type === "key", packet.timestamp, data]);
  }

  hear(data) {
    const block = sounds(data, this.heard);
    this.heard += data.length / 2;
    this.sounds.encode(block);
    block.close();
  }

  // The next picture, as NV12 in BT.709, and the sound under it.
  async add(data, timestamp, keyFrame, sound) {
    const {width: codedWidth, height: codedHeight} = this.config;
    const frame = new VideoFrame(data, {
      format: "NV12", codedWidth, codedHeight, timestamp,
      colorSpace: {primaries: "bt709", transfer: "bt709", matrix: "bt709", fullRange: false},
    });
    try {
      this.pictures.encode(frame, {keyFrame});
    } finally {
      frame.close();
    }
    if (sound.length) this.hear(sound);
    // Pictures the encoder still looks at stay in memory.
    if (++this.frames - this.shown >= KEPT) await this.watch.wait(this.pictures.flush());
    await this.watch.wait(turn());
    if (this.pictures.encodeQueueSize > 2) {
      await this.watch.wait(new Promise(done =>
        this.pictures.addEventListener("dequeue", done, {once: true})));
    }
  }

  async finish() {
    await this.watch.wait(this.pictures.flush());
    if (this.sounds) {
      this.hear(new Float32Array(4 * BLOCK * 2));
      await this.watch.wait(this.sounds.flush());
    }
  }

  // The packets since the last time.
  take() {
    return this.packets.splice(0);
  }

  close() {
    for (const codec of [this.pictures, this.sounds]) {
      if (codec && codec.state !== "closed") codec.close();
    }
  }
}

export async function openMovie(width, height, rate, bitrate, sound) {
  const config = await picture(width, height, rate, bitrate);
  if (!config) throw fault("size");
  if (sound) lead ??= await measure();
  return Object.assign(new Movie(config, sound), {lead: sound ? lead + BLOCK : 0});
}

// What works here, tried once after the page has loaded: 1 for pictures,
// 2 more for sound with them.
let able = 0;
export function movieAble() {
  return able;
}

(globalThis.requestIdleCallback ?? setTimeout)(async () => {
  try {
    const movie = await openMovie(320, 180, 24, 500000, false);
    try {
      await movie.add(new Uint8Array(320 * 180 * 3 / 2), 0, true, []);
      await movie.finish();
      if (!movie.avcc || movie.take().length !== 1) return;
    } finally {
      movie.close();
    }
    able = 1;
    lead = await measure();
    able = 3;
  } catch {
    // Sue offers what it writes itself.
  }
});
