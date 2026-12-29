import type { AudioDeviceItem } from "./types";

/** macOS 的 WebView 不支持共享窗口音频，候选人通道改由后端直接采集系统声音 */
export const IS_MAC = /Macintosh/.test(navigator.userAgent);

function downsampleToPcm16(input: Float32Array, inputRate: number): Int16Array {
  const targetRate = 16000;
  const ratio = inputRate / targetRate;
  const outLen = Math.floor(input.length / ratio);
  const pcm = new Int16Array(outLen);
  for (let i = 0; i < outLen; i++) {
    const idx = Math.min(input.length - 1, Math.floor(i * ratio));
    const s = Math.max(-1, Math.min(1, input[idx]));
    pcm[i] = s < 0 ? s * 0x8000 : s * 0x7fff;
  }
  return pcm;
}

function bytesToBase64(bytes: Uint8Array): string {
  let binary = "";
  const chunkSize = 0x8000;
  for (let i = 0; i < bytes.byteLength; i += chunkSize) {
    const sub = bytes.subarray(i, i + chunkSize);
    for (let j = 0; j < sub.length; j++) {
      binary += String.fromCharCode(sub[j]);
    }
  }
  return btoa(binary);
}

/** 枚举本机所有音频输入设备（支持系统默认、耳机麦、iPhone 连续互通麦、BlackHole 虚拟声卡等） */
export async function listAudioInputDevices(requestPermission = false): Promise<AudioDeviceItem[]> {
  if (!navigator.mediaDevices?.enumerateDevices) return [];
  if (requestPermission) {
    try {
      const tmp = await navigator.mediaDevices.getUserMedia({ audio: true, video: false });
      tmp.getTracks().forEach((t) => t.stop());
    } catch {
      // 用户拒绝或无麦克风时仍返回已有枚举
    }
  }
  const devices = await navigator.mediaDevices.enumerateDevices();
  return devices
    .filter((d) => d.kind === "audioinput")
    .map((d, idx) => ({
      deviceId: d.deviceId,
      label: d.label?.trim() || `音频输入设备 ${idx + 1}`,
    }));
}

/**
 * 实时音频采集器：支持指定具体设备 ID（耳机麦 / iPhone 麦 / BlackHole 虚拟声卡）
 * 或共享标签页/窗口音频，统一输出 16kHz 16-bit mono PCM Base64。
 */
export class PcmRecorder {
  private ctx: AudioContext | null = null;
  private stream: MediaStream | null = null;
  private processor: ScriptProcessorNode | null = null;
  private source: MediaStreamAudioSourceNode | null = null;

  async startMic(
    onChunk: (pcmBase64: string) => void,
    onLevel?: (level: number) => void,
    deviceId?: string
  ): Promise<void> {
    const audioConstraint: MediaTrackConstraints = {
      echoCancellation: true,
      noiseSuppression: true,
      autoGainControl: true,
    };
    if (deviceId && deviceId !== "default") {
      audioConstraint.deviceId = { exact: deviceId };
    }
    const stream = await navigator.mediaDevices.getUserMedia({
      audio: audioConstraint,
      video: false,
    });
    this.attachStream(stream, onChunk, onLevel);
  }

  /** 用于虚拟声卡（如 BlackHole / Loopback）或第二个物理麦，关闭回声消除保持原声 */
  async startDeviceRaw(
    deviceId: string,
    onChunk: (pcmBase64: string) => void,
    onLevel?: (level: number) => void
  ): Promise<void> {
    const audioConstraint: MediaTrackConstraints = {
      echoCancellation: false,
      noiseSuppression: false,
      autoGainControl: false,
    };
    if (deviceId && deviceId !== "default") {
      audioConstraint.deviceId = { exact: deviceId };
    }
    const stream = await navigator.mediaDevices.getUserMedia({
      audio: audioConstraint,
      video: false,
    });
    this.attachStream(stream, onChunk, onLevel);
  }

  async startDisplayAudio(
    onChunk: (pcmBase64: string) => void,
    onLevel?: (level: number) => void
  ): Promise<void> {
    if (!navigator.mediaDevices?.getDisplayMedia) {
      throw new Error(
        "当前系统 WebView 不支持捕获标签页音频，可在音频设备里将对手通道选为 BlackHole 虚拟声卡或 iPhone 麦克风"
      );
    }
    const stream = await navigator.mediaDevices.getDisplayMedia({
      audio: true,
      video: true,
    });
    const audioTracks = stream.getAudioTracks();
    if (audioTracks.length === 0) {
      stream.getTracks().forEach((t) => t.stop());
      throw new Error("未勾选「共享音频」，请重新选择会议窗口/标签页并勾选共享音频");
    }
    stream.getVideoTracks().forEach((t) => t.stop());
    const audioOnly = new MediaStream(audioTracks);
    this.attachStream(audioOnly, onChunk, onLevel);
  }

  private attachStream(
    stream: MediaStream,
    onChunk: (pcmBase64: string) => void,
    onLevel?: (level: number) => void
  ): void {
    this.stop();
    this.stream = stream;
    this.ctx = new AudioContext();
    const inputRate = this.ctx.sampleRate;
    this.source = this.ctx.createMediaStreamSource(stream);
    this.processor = this.ctx.createScriptProcessor(4096, 1, 1);

    this.processor.onaudioprocess = (ev) => {
      const input = ev.inputBuffer.getChannelData(0);
      if (onLevel) {
        let sum = 0;
        for (let i = 0; i < input.length; i++) sum += input[i] * input[i];
        onLevel(Math.min(100, Math.round(Math.sqrt(sum / input.length) * 420)));
      }
      const pcm = downsampleToPcm16(input, inputRate);
      onChunk(bytesToBase64(new Uint8Array(pcm.buffer)));
    };

    this.source.connect(this.processor);
    this.processor.connect(this.ctx.destination);
  }

  stop(): void {
    try {
      this.processor?.disconnect();
      this.source?.disconnect();
      this.stream?.getTracks().forEach((t) => t.stop());
      this.ctx?.close();
    } catch {
      // ignore
    }
    this.processor = null;
    this.source = null;
    this.stream = null;
    this.ctx = null;
  }
}

/** 录制固定秒数的 16kHz PCM 音频，用于 5 秒录入面试官声纹（支持实时音量回调） */
export async function recordVoiceprintSample(
  seconds: number,
  onTick?: (remainSec: number) => void,
  deviceId?: string,
  onLevel?: (level: number) => void
): Promise<string> {
  const audioConstraint: MediaTrackConstraints = {
    echoCancellation: true,
    noiseSuppression: true,
    autoGainControl: true,
  };
  if (deviceId && deviceId !== "default") {
    audioConstraint.deviceId = { exact: deviceId };
  }
  const stream = await navigator.mediaDevices.getUserMedia({
    audio: audioConstraint,
    video: false,
  });
  const ctx = new AudioContext();
  const inputRate = ctx.sampleRate;
  const source = ctx.createMediaStreamSource(stream);
  const processor = ctx.createScriptProcessor(4096, 1, 1);
  const chunks: Int16Array[] = [];
  let totalSamples = 0;

  processor.onaudioprocess = (ev) => {
    const input = ev.inputBuffer.getChannelData(0);
    if (onLevel) {
      let sum = 0;
      for (let i = 0; i < input.length; i++) sum += input[i] * input[i];
      onLevel(Math.min(100, Math.round(Math.sqrt(sum / input.length) * 420)));
    }
    const pcm = downsampleToPcm16(input, inputRate);
    chunks.push(pcm);
    totalSamples += pcm.length;
  };
  source.connect(processor);
  processor.connect(ctx.destination);

  for (let r = seconds; r > 0; r--) {
    onTick?.(r);
    await new Promise((res) => setTimeout(res, 1000));
  }

  processor.disconnect();
  source.disconnect();
  stream.getTracks().forEach((t) => t.stop());
  await ctx.close();

  const merged = new Int16Array(totalSamples);
  let offset = 0;
  for (const c of chunks) {
    merged.set(c, offset);
    offset += c.length;
  }
  return bytesToBase64(new Uint8Array(merged.buffer));
}
