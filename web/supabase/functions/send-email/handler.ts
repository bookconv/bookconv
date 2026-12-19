import { rpc, setting } from "../_shared/http.ts";

// Auth hook "Send Email". Refuses any email that did not come through the gate.

/** Check the signature that Auth adds, as described at standardwebhooks.com. */
async function verified(request: Request, body: string): Promise<boolean> {
  const id = request.headers.get("webhook-id") ?? "";
  const time = request.headers.get("webhook-timestamp") ?? "";
  if (!(Math.abs(Date.now() / 1000 - Number(time || NaN)) < 300)) return false;
  const secret = setting("SEND_EMAIL_HOOK_SECRET").replace(/^v1,whsec_/, "");
  const key = await crypto.subtle.importKey("raw", Uint8Array.from(atob(secret), (c) => c.charCodeAt(0)),
    { name: "HMAC", hash: "SHA-256" }, false, ["verify"]);
  for (const signature of (request.headers.get("webhook-signature") ?? "").split(" ")) {
    if (!signature.startsWith("v1,")) continue;
    let bytes;
    try {
      bytes = Uint8Array.from(atob(signature.slice(3)), (c) => c.charCodeAt(0));
    } catch {
      continue;
    }
    if (await crypto.subtle.verify("HMAC", key, bytes, new TextEncoder().encode(`${id}.${time}.${body}`))) return true;
  }
  return false;
}

function refuse(status: number, message: string): Response {
  return Response.json({ error: { http_code: status, message } }, { status });
}

export async function handler(request: Request): Promise<Response> {
  try {
    const body = await request.text();
    if (!await verified(request, body)) return refuse(401, "Bad signature");
    const { user, email_data: data } = JSON.parse(body);
    if (!["signup", "magiclink"].includes(data.email_action_type) || !/^\d{6,10}$/.test(data.token)) {
      return refuse(403, "This kind of email is turned off");
    }
    if (!await rpc<boolean>("gate_permit", { email: user.email })) return refuse(403, "Sign in on the website.");
    const sent = await fetch("https://api.resend.com/emails", {
      method: "POST",
      signal: AbortSignal.timeout(4000),
      headers: { "Content-Type": "application/json", Authorization: "Bearer " + setting("RESEND_API_KEY") },
      body: JSON.stringify({
        from: setting("MAIL_FROM"),
        to: [user.email],
        subject: "Your PageMink code: " + data.token,
        text: `Enter this code to sign in to PageMink:\n\n${data.token}\n\n` +
          "If you did not ask for it, ignore this email. Nobody can sign in without the code.\n",
      }),
    });
    await sent.body?.cancel();
    if (!sent.ok) throw new Error("Mail service answered " + sent.status);
    return Response.json({});
  } catch (error) {
    console.error(error instanceof Error ? error.message : "Unknown error");
    return refuse(500, "Could not send the email");
  }
}
