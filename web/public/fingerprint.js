const hex = bytes => Array.from(bytes, byte => byte.toString(16).padStart(2, "0")).join("");
const hash = async bytes => hex(new Uint8Array(await crypto.subtle.digest("SHA-256", bytes)));

function read(get) {
  try { return get() ?? null; }
  catch { return null; }
}

async function drawing(env) {
  const canvas = env.document.createElement("canvas");
  canvas.width = 96;
  canvas.height = 24;
  const ctx = canvas.getContext("2d");
  ctx.fillRect(2, 2, 20, 18);
  ctx.fillStyle = "#48c";
  ctx.font = "16px serif";
  ctx.fillText("Bookconv", 5, 17);
  return hash(ctx.getImageData(0, 0, 96, 24).data);
}

export async function device(env = globalThis) {
  const key = "bookconv-device";
  let id = env.localStorage.getItem(key);
  if (!/^[0-9a-f]{32}$/.test(id)) {
    id = hex(crypto.getRandomValues(new Uint8Array(16)));
    env.localStorage.setItem(key, id);
  }

  const gl = read(() => env.document.createElement("canvas").getContext("webgl"));
  const debug = read(() => gl.getExtension("WEBGL_debug_renderer_info"));
  const nav = key => read(() => env.navigator[key]);
  // Fixed order, with null placeholders for unavailable traits.
  const traits = [
    nav("userAgent"), nav("platform"), nav("languages"),
    read(() => env.Intl.DateTimeFormat().resolvedOptions().timeZone),
    read(() => env.screen.width), read(() => env.screen.height), read(() => env.screen.colorDepth),
    read(() => env.devicePixelRatio), nav("hardwareConcurrency"), nav("deviceMemory"), nav("maxTouchPoints"),
    await drawing(env).catch(() => null),
    read(() => gl.getParameter(debug?.UNMASKED_VENDOR_WEBGL ?? gl.VENDOR)),
    read(() => gl.getParameter(debug?.UNMASKED_RENDERER_WEBGL ?? gl.RENDERER)),
  ];
  return { id, traits: await hash(new TextEncoder().encode(JSON.stringify(traits))) };
}
