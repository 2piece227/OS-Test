// Downloads and unpacks the boot bundle on a thread of its own: the disk
// chunks that every boot reads, in the order in which it reads them.
self.onmessage = async ({ data: { url, chunk, count } }) => {
  try {
    // images change together: always ask whether the cached copy is current
    const r = await fetch(url, { cache: 'no-cache' });
    if (!r.ok) throw new Error(`${url}: HTTP ${r.status}`);
    const reader = r.body.pipeThrough(new DecompressionStream('gzip')).getReader();
    let buf = new Uint8Array(chunk), n = 0, sent = 0;
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      for (let at = 0; at < value.length;) {
        const k = Math.min(chunk - n, value.length - at);
        buf.set(value.subarray(at, at + k), n);
        at += k;
        n += k;
        if (n === chunk) {
          self.postMessage({ index: sent++, data: buf }, [buf.buffer]);
          buf = new Uint8Array(chunk);
          n = 0;
        }
      }
    }
    if (sent !== count || n) throw new Error(`bundle holds ${sent} chunks, expected ${count}`);
  } catch (e) {
    self.postMessage({ error: e.message });
  }
};
