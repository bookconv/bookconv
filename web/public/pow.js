export async function solve(challenge, bits, signal = new AbortController().signal, WorkerClass = globalThis.Worker) {
  signal.throwIfAborted();
  if (typeof challenge !== "string" || !Number.isInteger(bits) || bits < 14 || bits > 24) {
    throw new Error("Invalid challenge");
  }
  const worker = new WorkerClass(new URL("./pow-worker.js", import.meta.url), { type: "module" });
  let abort;
  try {
    return await new Promise((resolve, reject) => {
      abort = () => reject(signal.reason);
      signal.addEventListener("abort", abort);
      worker.onmessage = event => resolve(event.data);
      worker.onerror = () => reject(new Error("Browser check failed"));
      worker.postMessage({ challenge, bits });
    });
  } finally {
    signal.removeEventListener("abort", abort);
    worker.terminate();
  }
}
