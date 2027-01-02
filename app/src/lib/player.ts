// Live headset view from /api/stream/ws: a JSON header `{codec}`, the fMP4 init segment, then one
// moof+mdat per frame (agent: stream.rs, fmp4.rs). Ported from konsti219's fork (player.js).
//
// WebCodecs decodes every frame as it arrives and draws it to a canvas straight away, about a
// frame of latency. It needs a secure context (http://tauri.localhost counts, `*.localhost` is
// potentially trustworthy); without it the stream goes through Media Source Extensions, which
// buffers and has to be kept near the live edge.

export type PlayerMode = "webcodecs" | "mse";

export interface PlayerOptions {
  url: string;
  video: HTMLVideoElement;
  canvas: HTMLCanvasElement;
  /** "" once playing, otherwise a message to show. */
  onStatus: (status: string) => void;
  onMode?: (mode: PlayerMode) => void;
  /**
   * True once the connection is up but has been silent for `STALL_MS`, false when data is back
   * (or the connection is gone, which `onStatus` covers). The agent sends nothing while the
   * headset gives it no picture, so this is how "connected, but nothing to show" looks from here.
   */
  onStalled?: (stalled: boolean) => void;
}

type Handler = (data: ArrayBuffer) => void;

const KEYFRAME_REQUEST_MS = 1000;
const RETRY_MS = 2000;
/** After a stream that was playing ends: the agent restarts it for a new quality setting. */
const QUICK_RETRY_MS = 300;
/**
 * Silence that counts as a stall. A sleeping headset still sends about a frame a second, and
 * the agent's stats (every 2 s) have caught up by then, so the page can tell why.
 */
const STALL_MS = 4000;

export function startPlayer({ url, video, canvas, onStatus, onMode, onStalled }: PlayerOptions) {
  let ws: WebSocket | null = null;
  let retry: ReturnType<typeof setTimeout> | undefined;
  let closed = false;
  let teardown = () => {};
  // When the stream last delivered anything (or, before its first message, when it opened);
  // 0 while there is no connection.
  let heardAt = 0;
  let stalled = false;
  const setStalled = (value: boolean) => {
    if (stalled === value) return;
    stalled = value;
    onStalled?.(value);
  };
  const watchdog = setInterval(() => setStalled(heardAt > 0 && performance.now() - heardAt > STALL_MS), 1000);

  const connect = () => {
    const socket = new WebSocket(url);
    ws = socket;
    socket.binaryType = "arraybuffer";
    let playing = false;
    const heard = () => {
      if (ws !== socket) return;
      heardAt = performance.now();
      setStalled(false);
    };
    // Starts the clock. After a quick retry it is already running, and a stream that was
    // stalled before stays so until something arrives.
    socket.onopen = () => {
      if (ws === socket && !heardAt) heardAt = performance.now();
    };
    // The header comes first and picks the decoder; picking is async, so frames that arrive meanwhile wait.
    socket.onmessage = async event => {
      heard();
      if (typeof event.data !== "string") return;
      teardown();
      const { codec } = JSON.parse(event.data);
      const pending: ArrayBuffer[] = [];
      let handler: Handler | null = null;
      socket.onmessage = m => {
        heard();
        playing = true;
        if (handler) handler(m.data);
        else pending.push(m.data);
      };
      handler = await choose(codec, socket);
      if (handler) pending.splice(0).forEach(handler);
    };
    socket.onclose = () => {
      teardown();
      if (closed || ws !== socket) return;
      // A stream that was playing is picked up again at once, with the last frame left standing.
      if (!playing) {
        heardAt = 0;
        setStalled(false);
        onStatus("Reconnecting…");
      }
      retry = setTimeout(connect, playing ? QUICK_RETRY_MS : RETRY_MS);
    };
  };

  const choose = async (codec: string, socket: WebSocket): Promise<Handler | null> => {
    if (typeof VideoDecoder !== "undefined") {
      const support = await VideoDecoder.isConfigSupported({ codec }).catch(() => null);
      if (support?.supported) return webCodecs(codec, socket);
    }
    const type = `video/mp4; codecs="${codec}"`;
    if (typeof MediaSource !== "undefined" && MediaSource.isTypeSupported(type)) return mse(type);
    onStatus(`This device can't play ${codec}`);
    closed = true;
    socket.close();
    return null;
  };

  const webCodecs = (codec: string, socket: WebSocket): Handler => {
    onMode?.("webcodecs");
    video.hidden = true;
    canvas.hidden = false;
    const ctx = canvas.getContext("2d")!;
    let lengthSize = 4;
    let haveKey = false;
    let n = 0;
    let asked = 0;
    // Otherwise a skip freezes the picture until the next scheduled keyframe.
    const requestKeyframe = () => {
      const now = performance.now();
      if (now - asked < KEYFRAME_REQUEST_MS || socket.readyState !== WebSocket.OPEN) return;
      asked = now;
      socket.send("keyframe");
    };
    const decoder = new VideoDecoder({
      output: frame => {
        if (canvas.width !== frame.displayWidth || canvas.height !== frame.displayHeight) {
          canvas.width = frame.displayWidth;
          canvas.height = frame.displayHeight;
        }
        ctx.drawImage(frame, 0, 0);
        frame.close();
      },
      error: err => {
        onStatus(`Decoder error: ${err.message}`);
        socket.close();
      },
    });
    teardown = () => {
      if (decoder.state !== "closed") decoder.close();
      teardown = () => {};
    };
    onStatus("");
    return data => {
      const bytes = new Uint8Array(data);
      if (decoder.state === "unconfigured") {
        const avcC = findBox(bytes, "avcC");
        if (!avcC) return;
        lengthSize = (avcC[4] & 3) + 1;
        decoder.configure({ codec, description: avcC, optimizeForLatency: true });
        return;
      }
      const mdat = topLevelBox(bytes, "mdat");
      if (!mdat) return;
      const key = hasIdr(mdat, lengthSize);
      // Fell behind (slow device or a burst): skip ahead to the next keyframe.
      if (decoder.decodeQueueSize > 4 && !key) haveKey = false;
      if (decoder.state !== "configured") return;
      if (!haveKey && !key) {
        requestKeyframe();
        return;
      }
      haveKey = true;
      decoder.decode(new EncodedVideoChunk({ type: key ? "key" : "delta", timestamp: n++ * 33333, data: mdat }));
    };
  };

  const mse = (type: string): Handler => {
    onMode?.("mse");
    canvas.hidden = true;
    video.hidden = false;
    const source = new MediaSource();
    const objectUrl = URL.createObjectURL(source);
    video.src = objectUrl;
    let buffer: SourceBuffer | null = null;
    const queue: ArrayBuffer[] = [];
    const pump = () => {
      if (buffer && !buffer.updating && queue.length) buffer.appendBuffer(queue.shift()!);
    };
    source.addEventListener(
      "sourceopen",
      () => {
        const b = source.addSourceBuffer(type);
        buffer = b;
        b.mode = "sequence";
        b.addEventListener("updateend", () => {
          keepLive(b);
          pump();
        });
        pump();
      },
      { once: true },
    );
    teardown = () => {
      URL.revokeObjectURL(objectUrl);
      teardown = () => {};
    };
    onStatus("");
    return data => {
      queue.push(data);
      pump();
    };
  };

  // MSE buffers. Play faster as soon as we're a few frames behind; seek only when far behind,
  // since a seek restarts decoding at the previous keyframe (seeking on every frame gave ~3 fps).
  const keepLive = (buffer: SourceBuffer) => {
    if (buffer.updating || !buffer.buffered.length) return;
    const start = buffer.buffered.start(0);
    const end = buffer.buffered.end(buffer.buffered.length - 1);
    const behind = end - video.currentTime;
    if (video.currentTime < start || behind > 1) video.currentTime = Math.max(start, end - 0.05);
    video.playbackRate = behind > 0.25 ? 1.5 : behind > 0.1 ? 1.15 : 1.0;
    if (video.paused) video.play().catch(() => {});
    if (video.currentTime - start > 10) buffer.remove(start, video.currentTime - 5);
  };

  connect();
  return {
    /** A text command for the agent (`gaze on`, `quality low`); dropped while the socket isn't open. */
    send(command: string) {
      if (ws?.readyState === WebSocket.OPEN) ws.send(command);
    },
    close() {
      closed = true;
      clearTimeout(retry);
      clearInterval(watchdog);
      teardown();
      ws?.close();
    },
  };
}

// fMP4 is a tree of [size u32][type][payload] boxes. avcC sits deep in the init segment, but its
// fourcc doesn't occur elsewhere there, so a byte search is enough.
function findBox(bytes: Uint8Array, type: string) {
  const t = [...type].map(c => c.charCodeAt(0));
  for (let i = 4; i + 4 <= bytes.length; i++) {
    if (bytes[i] === t[0] && bytes[i + 1] === t[1] && bytes[i + 2] === t[2] && bytes[i + 3] === t[3]) {
      const size = readU32(bytes, i - 4);
      if (size >= 8 && i - 4 + size <= bytes.length) return bytes.subarray(i + 4, i - 4 + size);
    }
  }
  return null;
}

function topLevelBox(bytes: Uint8Array, type: string) {
  for (let off = 0; off + 8 <= bytes.length; ) {
    const size = readU32(bytes, off);
    if (size < 8) return null;
    if (String.fromCharCode(...bytes.subarray(off + 4, off + 8)) === type) return bytes.subarray(off + 8, off + size);
    off += size;
  }
  return null;
}

// The sample is length-prefixed NAL units; type 5 is an IDR slice.
function hasIdr(sample: Uint8Array, lengthSize: number) {
  for (let off = 0; off + lengthSize < sample.length; ) {
    let len = 0;
    for (let i = 0; i < lengthSize; i++) len = len * 256 + sample[off + i];
    if ((sample[off + lengthSize] & 0x1f) === 5) return true;
    off += lengthSize + len;
  }
  return false;
}

function readU32(b: Uint8Array, off: number) {
  return ((b[off] << 24) | (b[off + 1] << 16) | (b[off + 2] << 8) | b[off + 3]) >>> 0;
}
