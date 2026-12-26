/** Decodes scrcpy H.264 packets with WebCodecs and draws them on a canvas. */

const FLAG_SESSION = 0x80;
const FLAG_CONFIG = 0x40;
const FLAG_KEY = 0x20;
const HEADER = 12;
// Above this many waiting frames, skip ahead to the next key frame instead of lagging behind.
const MAX_QUEUE = 12;

/** Reads "avc1.PPCCLL" from the SPS of an Annex B config packet. */
export function avcCodecString(config: Uint8Array): string | null {
  for (let i = 0; i + 6 < config.length; i++) {
    if (config[i] === 0 && config[i + 1] === 0 && config[i + 2] === 1 && (config[i + 3] & 0x1f) === 7) {
      const hex = [...config.subarray(i + 4, i + 7)].map((b) => b.toString(16).padStart(2, "0"));
      return `avc1.${hex.join("")}`;
    }
  }
  return null;
}

export async function canDecodeH264(): Promise<boolean> {
  if (typeof VideoDecoder === "undefined") return false;
  try {
    const res = await VideoDecoder.isConfigSupported({ codec: "avc1.640028", optimizeForLatency: true });
    return res.supported === true;
  } catch {
    return false;
  }
}

export class ScrcpyPlayer {
  width = 0;
  height = 0;
  private decoder: VideoDecoder | null = null;
  private config: Uint8Array | null = null;
  private waitKey = true;
  private closed = false;
  private readonly ctx: CanvasRenderingContext2D;

  constructor(
    private readonly canvas: HTMLCanvasElement,
    private readonly requestKeyFrame: () => void,
    private readonly onError: (message: string) => void
  ) {
    const ctx = canvas.getContext("2d", { alpha: false });
    if (!ctx) throw new Error("Canvas 2D");
    this.ctx = ctx;
  }

  push(packet: Uint8Array) {
    if (this.closed || packet.length < HEADER) return;
    const view = new DataView(packet.buffer, packet.byteOffset, packet.byteLength);
    const flags = packet[0];
    if (flags & FLAG_SESSION) {
      this.width = view.getUint32(4);
      this.height = view.getUint32(8);
      return;
    }
    const payload = packet.subarray(HEADER);
    if (flags & FLAG_CONFIG) {
      this.configure(payload.slice());
      return;
    }
    if (!this.decoder || !this.config) return;

    const key = (flags & FLAG_KEY) !== 0;
    if (!key && !this.waitKey && this.decoder.decodeQueueSize > MAX_QUEUE) {
      this.waitKey = true;
      this.requestKeyFrame();
    }
    if (this.waitKey && !key) return;
    this.waitKey = false;

    let data = payload;
    if (key) {
      data = new Uint8Array(this.config.length + payload.length);
      data.set(this.config);
      data.set(payload, this.config.length);
    }
    // The top three bits are flags; the rest is the timestamp in microseconds.
    const timestamp = (view.getUint32(0) & 0x1fffffff) * 2 ** 32 + view.getUint32(4);
    try {
      this.decoder.decode(new EncodedVideoChunk({ type: key ? "key" : "delta", timestamp, data }));
    } catch (err) {
      this.fail(String(err));
    }
  }

  close() {
    this.closed = true;
    this.closeDecoder();
  }

  private configure(config: Uint8Array) {
    const codec = avcCodecString(config);
    if (!codec) {
      this.fail("H.264 SPS");
      return;
    }
    this.closeDecoder();
    this.config = config;
    this.waitKey = true;
    const decoder = new VideoDecoder({
      output: (frame) => {
        if (!this.closed && this.decoder === decoder) {
          if (this.canvas.width !== frame.displayWidth || this.canvas.height !== frame.displayHeight) {
            this.canvas.width = frame.displayWidth;
            this.canvas.height = frame.displayHeight;
          }
          this.ctx.drawImage(frame, 0, 0);
        }
        frame.close();
      },
      error: (err) => {
        if (this.decoder === decoder) this.fail(err.message);
      },
    });
    this.decoder = decoder;
    try {
      decoder.configure({ codec, optimizeForLatency: true });
    } catch (err) {
      this.fail(String(err));
    }
  }

  private closeDecoder() {
    const decoder = this.decoder;
    this.decoder = null;
    if (decoder && decoder.state !== "closed") decoder.close();
  }

  private fail(message: string) {
    if (this.closed) return;
    this.close();
    this.onError(message);
  }
}
