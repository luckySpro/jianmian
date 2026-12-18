/**
 * 实时麦克风采集器：将系统采样率下采样至 16kHz 16-bit mono PCM，
 * 编码为 Base64 推送给 Rust 百炼 WebSocket ASR 与录音落盘模块。
 */
export class PcmRecorder {
  private ctx: AudioContext | null = null;
  private stream: MediaStream | null = null;
  private processor: ScriptProcessorNode | null = null;
  private source: MediaStreamAudioSourceNode | null = null;

  async start(
    onChunk: (pcmBase64: string) => void,
    onLevel: (level: number) => void
  ): Promise<void> {
    this.stop();
    this.stream = await navigator.mediaDevices.getUserMedia({
      audio: {
        echoCancellation: true,
        noiseSuppression: true,
        autoGainControl: true,
      },
      video: false,
    });
    this.ctx = new AudioContext();
    const inputRate = this.ctx.sampleRate;
    const targetRate = 16000;

    this.source = this.ctx.createMediaStreamSource(this.stream);
    this.processor = this.ctx.createScriptProcessor(4096, 1, 1);

    this.processor.onaudioprocess = (ev) => {
      const input = ev.inputBuffer.getChannelData(0);
      // 计算音量 RMS (0~100)
      let sum = 0;
      for (let i = 0; i < input.length; i++) sum += input[i] * input[i];
      const rms = Math.sqrt(sum / input.length);
      onLevel(Math.min(100, Math.round(rms * 420)));

      // 线性下采样至 16kHz
      const ratio = inputRate / targetRate;
      const outLen = Math.floor(input.length / ratio);
      const pcm = new Int16Array(outLen);
      for (let i = 0; i < outLen; i++) {
        const idx = Math.min(input.length - 1, Math.floor(i * ratio));
        const s = Math.max(-1, Math.min(1, input[idx]));
        pcm[i] = s < 0 ? s * 0x8000 : s * 0x7fff;
      }

      const bytes = new Uint8Array(pcm.buffer);
      let binary = "";
      for (let i = 0; i < bytes.byteLength; i++) {
        binary += String.fromCharCode(bytes[i]);
      }
      onChunk(btoa(binary));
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
      // ignore cleanup errors
    }
    this.processor = null;
    this.source = null;
    this.stream = null;
    this.ctx = null;
  }
}
