// deno test --allow-env web/supabase/functions/
import { handler as account } from "./account/handler.ts";
import { handler as gate } from "./gate/handler.ts";
import { handler as sendEmail } from "./send-email/handler.ts";

const secret = btoa("a test secret that is long enough");
for (const [name, value] of Object.entries({
  SUPABASE_URL: "https://project.test", SUPABASE_SECRET_KEYS: '{"default":"sb_secret_test"}', SUPABASE_PUBLISHABLE_KEYS: '{"default":"sb_publishable_test"}',
  SITE_URL: "https://books.test/", SEND_EMAIL_HOOK_SECRET: "v1,whsec_" + secret, RESEND_API_KEY: "mail-key",
  MAIL_FROM: "PageMink <code@books.test>",
})) Deno.env.set(name, value);

function equal(actual: unknown, expected: unknown) {
  const [a, b] = [JSON.stringify(actual), JSON.stringify(expected)];
  if (a !== b) throw new Error(`got ${a}, expected ${b}`);
}

/** Answer outgoing requests from a table, and record them. */
async function withServer(answers: Record<string, unknown>, run: (calls: { path: string; body: string; headers: Headers }[]) => Promise<void>) {
  const real = globalThis.fetch;
  const calls: { path: string; body: string; headers: Headers }[] = [];
  globalThis.fetch = (input, init) => {
    const path = (init?.method ?? "GET") + " " + String(input).replace("https://project.test", "");
    calls.push({ path, body: String(init?.body ?? ""), headers: new Headers(init?.headers) });
    if (!(path in answers)) throw new Error("Unexpected request " + path);
    const answer = answers[path];
    const next = Array.isArray(answer) && Array.isArray(answer[0]) ? answer.shift() : answer;
    return Promise.resolve(typeof next === "number" ? new Response("{}", { status: next }) : Response.json(next));
  };
  const error = console.error;
  console.error = () => {};
  try {
    await run(calls);
  } finally {
    globalThis.fetch = real;
    console.error = error;
  }
}

const device = { id: "0".repeat(32), traits: "1".repeat(64) };
function ask(path: string, body: unknown, headers: Record<string, string> = {}) {
  return new Request("https://project.test/functions/v1/" + path, {
    method: "POST", body: JSON.stringify(body),
    headers: { origin: "https://books.test", "cf-connecting-ip": "203.0.113.9", "x-forwarded-for": "6.6.6.6", ...headers },
  });
}

Deno.test("the gate uses the real address and then asks Auth for one code", () =>
  withServer({ "POST /rest/v1/rpc/gate_start": {}, "POST /auth/v1/otp": {} }, async (calls) => {
    const response = await gate(ask("gate/start", { email: " A@site.org ", device, challenge: "c", nonce: "1" }));
    equal([response.status, await response.json()], [200, {}]);
    equal(JSON.parse(calls[0].body).ip, "203.0.113.9");
    equal(JSON.parse(calls[1].body), { email: "a@site.org", create_user: true });
    equal(calls[1].headers.get("sb-forwarded-for"), "203.0.113.9");
    equal([calls[1].headers.get("apikey"), calls[1].headers.get("authorization")], ["sb_secret_test", null]);
  }));

Deno.test("a refused request never reaches Auth", () =>
  withServer({ "POST /rest/v1/rpc/gate_start": { error: "slow_down", retry: 90 } }, async (calls) => {
    const response = await gate(ask("gate/start", { email: "a@site.org", device, challenge: "c", nonce: "1" }));
    equal([response.status, await response.json(), calls.length], [429, { error: "slow_down", retry: 90 }, 1]);
  }));

Deno.test("other sites, missing addresses, odd bodies, and failures are refused without details", () =>
  withServer({ "POST /rest/v1/rpc/gate_challenge": 500 }, async (calls) => {
    equal((await gate(ask("gate/challenge", { device }, { origin: "https://evil.test" }))).status, 403);
    equal((await gate(ask("gate/challenge", { device }, { "cf-connecting-ip": "" }))).status, 503);
    equal((await gate(ask("gate/challenge", { device, more: "x".repeat(5000) }))).status, 400);
    equal((await gate(ask("gate/challenge", [1]))).status, 400);
    equal((await gate(ask("gate/start", { email: { a: 1 }, device, challenge: "c", nonce: "1" }))).status, 400);
    equal(calls.length, 0);
    const failed = await gate(ask("gate/challenge", { device }));
    equal([failed.status, await failed.json()], [503, { error: "busy", retry: 60 }]);
  }));

async function hook(payload: unknown, change: { body?: string; time?: number } = {}) {
  const body = JSON.stringify(payload);
  const time = String(change.time ?? Math.floor(Date.now() / 1000));
  const key = await crypto.subtle.importKey("raw", new TextEncoder().encode(atob(secret)), { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
  const signature = new Uint8Array(await crypto.subtle.sign("HMAC", key, new TextEncoder().encode(`id.${time}.${body}`)));
  return new Request("https://project.test/functions/v1/send-email", {
    method: "POST", body: change.body ?? body,
    headers: { "webhook-id": "id", "webhook-timestamp": time, "webhook-signature": "v1,AAAA v1," + btoa(String.fromCharCode(...signature)) },
  });
}
const email = { user: { email: "a@site.org" }, email_data: { token: "12345678", email_action_type: "magiclink" } };

Deno.test("an email goes out once, signed and permitted", () =>
  withServer({ "POST /rest/v1/rpc/gate_permit": true, "POST https://api.resend.com/emails": {} }, async (calls) => {
    equal((await sendEmail(await hook(email))).status, 200);
    const message = JSON.parse(calls[1].body);
    equal([message.to, message.text.includes("12345678")], [["a@site.org"], true]);
    equal(calls[1].headers.get("authorization"), "Bearer mail-key");
  }));

Deno.test("no email without a permit, a valid signature, or for other purposes", () =>
  withServer({ "POST /rest/v1/rpc/gate_permit": false }, async (calls) => {
    equal((await sendEmail(await hook(email))).status, 403);
    equal(calls.length, 1);
    equal((await sendEmail(await hook(email, { body: JSON.stringify(email).replace("a@", "b@") }))).status, 401);
    equal((await sendEmail(await hook(email, { time: 1000 }))).status, 401);
    equal((await sendEmail(new Request("https://project.test/", { method: "POST", body: "{}" }))).status, 401);
    equal((await sendEmail(await hook({ ...email, email_data: { token: "12345678", email_action_type: "recovery" } }))).status, 403);
    equal(calls.length, 1);
  }));

const id = "11111111-1111-4111-8111-111111111111";
Deno.test("deleting an account removes the files first", () =>
  withServer({
    "GET /auth/v1/user": { id },
    "POST /storage/v1/object/list/library": [[{ name: "one" }, { name: "two" }], []].map((page) => page) as unknown,
    "DELETE /storage/v1/object/library": [{ name: "one" }],
    ["DELETE /auth/v1/admin/users/" + id]: {},
  }, async (calls) => {
    equal((await account(ask("account/delete", {}, { authorization: "Bearer mine" }))).status, 200);
    equal(calls[0].headers.get("authorization"), "Bearer mine");
    equal(JSON.parse(calls[2].body), { prefixes: [id + "/one", id + "/two"] });
    equal(calls.at(-1)?.path, "DELETE /auth/v1/admin/users/" + id);
  }));

Deno.test("an account stays when nobody is signed in or a file cannot be deleted", async () => {
  await withServer({ "GET /auth/v1/user": 401 }, async (calls) => {
    equal((await account(ask("account/delete", {}))).status, 401);
    equal(calls.length, 1);
  });
  await withServer({
    "GET /auth/v1/user": { id }, "POST /storage/v1/object/list/library": [[{ name: "one" }]], "DELETE /storage/v1/object/library": 500,
  }, async (calls) => {
    equal((await account(ask("account/delete", {}))).status, 503);
    equal(calls.some((call) => call.path.includes("admin")), false);
  });
});
