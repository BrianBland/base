// JSON interface to the base-pq-playground-wasm module (see its README). Works in browsers and in node.

export class PlaygroundWasm {
  constructor(instance) {
    this.exports = instance.exports;
    this.encoder = new TextEncoder();
    this.decoder = new TextDecoder();
  }

  static async fromBytes(bytes) {
    const { instance } = await WebAssembly.instantiate(bytes, {});
    return new PlaygroundWasm(instance);
  }

  // Runs one operation and returns its result, or throws the module's error message.
  call(op, fields = {}) {
    const { memory, playground_alloc, playground_call, playground_free } = this.exports;
    const request = this.encoder.encode(JSON.stringify({ op, ...fields }));
    const ptr = playground_alloc(request.length) >>> 0;
    new Uint8Array(memory.buffer, ptr, request.length).set(request);
    const packed = playground_call(ptr, request.length);
    const outPtr = Number(packed >> 32n);
    const outLen = Number(packed & 0xffffffffn);
    const text = this.decoder.decode(new Uint8Array(memory.buffer, outPtr, outLen).slice());
    playground_free(outPtr, outLen);
    const response = JSON.parse(text);
    if ('error' in response) throw new Error(response.error);
    return response.ok;
  }
}

export function randomHex(bytes) {
  const buffer = crypto.getRandomValues(new Uint8Array(bytes));
  return '0x' + Array.from(buffer, (byte) => byte.toString(16).padStart(2, '0')).join('');
}
