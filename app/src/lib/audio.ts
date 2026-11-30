// Live Frame audio from /api/stream/audio/ws: a JSON header `{codec: "pcm_s16le", sample_rate,
// channels}` (or `{error}`), then ~10 ms blocks of interleaved s16le PCM (agent: audio.rs).
//
// Each block becomes an AudioBuffer scheduled right after the previous one, a little ahead of
// "now" to absorb network jitter. Too far ahead (a burst after a stall) → drop blocks until
// we're back near the target, so the sound stays about as live as the WebCodecs video.
// Works without a secure context (no AudioWorklet); the AudioContext must be created in a
// user gesture, which is why the caller owns it.

/** Scheduled audio kept ahead of playback. */
const TARGET_LEAD = 0.06;
/** Above this, drop incoming blocks until back at the target. */
const MAX_LEAD = 0.2;
const RETRY_MS = 2000;

export interface AudioOptions {
  url: string;
  context: AudioContext;
  /** "" while playing, otherwise a message to show. */
  onStatus: (status: string) => void;
}

export function startAudio({ url, context, onStatus }: AudioOptions) {
  let ws: WebSocket | null = null;
  let retry: ReturnType<typeof setTimeout> | undefined;
  let closed = false;

  const connect = () => {
    const socket = new WebSocket(url);
    ws = socket;
    socket.binaryType = "arraybuffer";
    let format: { sample_rate: number; channels: number } | null = null;
    let next = 0;
    let catchingUp = false;

    socket.onmessage = event => {
      if (typeof event.data === "string") {
        const header = JSON.parse(event.data);
        if (header.error) {
          onStatus("Audio unavailable");
          console.warn("audio:", header.error);
          return;
        }
        if (header.codec !== "pcm_s16le") {
          onStatus(`Can't play ${header.codec}`);
          closed = true;
          socket.close();
          return;
        }
        format = header;
        onStatus("");
        return;
      }
      if (!format) return;
      const now = context.currentTime;
      // Ran dry (stall, or the Frame was silent and its sink suspended): rebuild the lead.
      if (next < now + 0.005) next = now + TARGET_LEAD;
      const lead = next - now;
      if (lead > MAX_LEAD) catchingUp = true;
      if (catchingUp) {
        if (lead > TARGET_LEAD) return;
        catchingUp = false;
      }
      const buffer = toAudioBuffer(context, new Int16Array(event.data), format.channels, format.sample_rate);
      const source = context.createBufferSource();
      source.buffer = buffer;
      source.connect(context.destination);
      source.start(next);
      next += buffer.duration;
    };
    socket.onclose = () => {
      if (closed || ws !== socket) return;
      onStatus("Audio reconnecting…");
      retry = setTimeout(connect, RETRY_MS);
    };
  };

  connect();
  return {
    close() {
      closed = true;
      clearTimeout(retry);
      ws?.close();
    },
  };
}

function toAudioBuffer(context: AudioContext, samples: Int16Array, channels: number, sampleRate: number) {
  const frames = Math.floor(samples.length / channels);
  const buffer = context.createBuffer(channels, Math.max(frames, 1), sampleRate);
  for (let c = 0; c < channels; c++) {
    const out = buffer.getChannelData(c);
    for (let i = 0; i < frames; i++) out[i] = samples[i * channels + c] / 32768;
  }
  return buffer;
}
