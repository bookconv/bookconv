export class Refusal extends Error {
  constructor(public status: number, public code: string, public retry?: number) {
    super(code);
  }
}

export function setting(name: string): string {
  const value = Deno.env.get(name);
  if (!value) throw new Error("Missing setting " + name);
  return value;
}

/** One of the project's own keys. Supabase provides them as JSON objects of names and keys. */
export function projectKey(kind: "SECRET" | "PUBLISHABLE"): string {
  const key = Object.values(JSON.parse(setting(`SUPABASE_${kind}_KEYS`)))[0];
  if (typeof key !== "string") throw new Error(`No ${kind.toLowerCase()} key`);
  return key;
}

/** A request to this project's own API with the secret key. */
export function internal(path: string, body?: unknown, options: RequestInit = {}): Promise<Response> {
  return fetch(setting("SUPABASE_URL") + path, {
    method: body === undefined ? "GET" : "POST",
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(8000),
    ...options,
    headers: { "Content-Type": "application/json", apikey: projectKey("SECRET"), ...options.headers },
  });
}

export async function rpc<T>(name: string, body: unknown): Promise<T> {
  const response = await internal("/rest/v1/rpc/" + name, body);
  if (!response.ok) throw new Error(name + " failed with " + response.status);
  return await response.json();
}

/** Read a small JSON object. */
export async function readBody(request: Request, limit = 4096): Promise<Record<string, unknown>> {
  const reader = request.body?.getReader();
  const chunks: Uint8Array[] = [];
  let size = 0;
  while (reader) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.length;
    if (size > limit) {
      await reader.cancel();
      throw new Refusal(400, "invalid");
    }
    chunks.push(value);
  }
  try {
    const value = JSON.parse(new TextDecoder().decode(await new Blob(chunks as BlobPart[]).arrayBuffer()));
    if (value && typeof value === "object" && !Array.isArray(value)) return value;
  } catch { /* Answered below. */ }
  throw new Refusal(400, "invalid");
}

/** Answer browsers on SITE_URL only, and never show them an internal error. */
export function serve(route: (request: Request, path: string) => Promise<unknown>) {
  return async (request: Request): Promise<Response> => {
    const site = new URL(setting("SITE_URL")).origin;
    const headers: Record<string, string> = {
      "Access-Control-Allow-Origin": site,
      "Access-Control-Allow-Headers": "apikey, authorization, content-type",
      "Access-Control-Allow-Methods": "POST",
      "Access-Control-Max-Age": "86400",
      "Cache-Control": "no-store",
      "Vary": "Origin",
    };
    if (request.method === "OPTIONS") return new Response(null, { status: 204, headers });
    try {
      if (request.method !== "POST" || request.headers.get("origin") !== site) throw new Refusal(403, "refused");
      return Response.json(await route(request, new URL(request.url).pathname.split("/").pop() ?? ""), { headers });
    } catch (error) {
      const refusal = error instanceof Refusal ? error : new Refusal(503, "busy", 60);
      if (!(error instanceof Refusal)) console.error(error instanceof Error ? error.message : "Unknown error");
      return Response.json({ error: refusal.code, retry: refusal.retry }, { status: refusal.status, headers });
    }
  };
}
