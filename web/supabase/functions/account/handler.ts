import { internal, projectKey, Refusal, serve, setting } from "../_shared/http.ts";

/** Delete the signed-in person's files, books, and account. */
export const handler = serve(async (request, path) => {
  if (path !== "delete") throw new Refusal(400, "invalid");
  const authorization = request.headers.get("authorization") ?? "";
  const who = await fetch(setting("SUPABASE_URL") + "/auth/v1/user", {
    headers: { apikey: projectKey("PUBLISHABLE"), Authorization: authorization },
    signal: AbortSignal.timeout(8000),
  });
  if (who.status === 401 || who.status === 403) throw new Refusal(401, "signed_out");
  if (!who.ok) throw new Error("user lookup failed with " + who.status);
  const { id } = await who.json();
  if (!/^[0-9a-f-]{36}$/.test(id)) throw new Error("Unexpected user id");

  // Files first. If a step fails, the account is still there and the person can try again.
  while (true) {
    const list = await internal("/storage/v1/object/list/library", { prefix: id, limit: 500 });
    if (!list.ok) throw new Error("listing files failed with " + list.status);
    const prefixes = (await list.json()).map((file: { name: string }) => id + "/" + file.name);
    if (!prefixes.length) break;
    const removed = await internal("/storage/v1/object/library", { prefixes }, { method: "DELETE" });
    if (!removed.ok || !(await removed.json()).length) throw new Error("deleting files failed with " + removed.status);
  }
  const deleted = await internal("/auth/v1/admin/users/" + id, undefined, { method: "DELETE" });
  await deleted.body?.cancel();
  if (!deleted.ok) throw new Error("deleting the account failed with " + deleted.status);
  return {};
});
