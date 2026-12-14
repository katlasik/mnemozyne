// Forwards raw microphone samples (mono, at the AudioContext sample rate) to the main thread.
class RecorderProcessor extends AudioWorkletProcessor {
  process(inputs) {
    const channel = inputs[0] && inputs[0][0];
    if (channel) this.port.postMessage(channel.slice(0));
    return true;
  }
}

registerProcessor("recorder", RecorderProcessor);
