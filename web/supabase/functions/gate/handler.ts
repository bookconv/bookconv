import { internal, readBody, Refusal, rpc, serve } from "../_shared/http.ts";

type Answer = { error?: string; retry?: number; [key: string]: unknown };
const statuses: Record<string, number> = { invalid: 400, refused: 403, challenge: 409, slow_down: 429 };

/** The address as seen by Cloudflare, in front of Supabase. Callers can forge X-Forwarded-For. */
function address(request: Request): string {
  const header = Deno.env.get("CLIENT_IP_HEADER") || "cf-connecting-ip";
  const ip = request.headers.get(header)?.trim();
  // Without it every limit by address would be wrong, so let nobody in.
  if (!ip) throw new Error("No header " + header);
  return ip;
}

function checked(answer: Answer): Answer {
  if (answer.error) throw new Refusal(statuses[answer.error] ?? 400, answer.error, answer.retry);
  return answer;
}

export const handler = serve(async (request, path) => {
  const body = await readBody(request);
  const { id, traits } = (body.device ?? {}) as Record<string, unknown>;
  const ip = address(request);
  if (path === "challenge") return checked(await rpc<Answer>("gate_challenge", { ip, device: id, traits }));
  if (path !== "start") throw new Refusal(400, "invalid");

  const { email, challenge, nonce } = body;
  if (![id, traits, email, challenge, nonce].every((value) => typeof value === "string")) throw new Refusal(400, "invalid");
  checked(await rpc<Answer>("gate_start", { ip, device: id, traits, email, challenge, nonce }));
  // Auth calls our two hooks, which look for the permit that gate_start left.
  const sent = await internal("/auth/v1/otp", { email: (email as string).trim().toLowerCase(), create_user: true }, {
    headers: { "Sb-Forwarded-For": ip },
  });
  await sent.body?.cancel();
  if (sent.status === 429) throw new Refusal(429, "slow_down", 60);
  if (!sent.ok) throw new Error("otp failed with " + sent.status);
  return {};
});
