import { device } from "./fingerprint.js";
import { solve } from "./pow.js";
import config from "./config.js";

export function createAccount({ supabaseUrl, supabaseKey } = config, env = globalThis) {
  if (!supabaseUrl || !supabaseKey) return null;
  const key = "pagemink-session:" + supabaseUrl;
  const events = new EventTarget();
  let session = read();
  let controller = new AbortController();
  let refreshing;

  function read() {
    try { return JSON.parse(env.localStorage.getItem(key)); }
    catch { return null; }
  }

  function adopt(next) {
    const changed = session?.login !== next?.login;
    session = next;
    if (changed) {
      controller.abort();
      controller = new AbortController();
      refreshing = null;
      events.dispatchEvent(new Event("change"));
    }
  }
  env.addEventListener("storage", event => {
    if (event.key === key || event.key === null) adopt(read());
  });

  function save(data, login = crypto.randomUUID()) {
    const { access_token, refresh_token, expires_in, expires_at, user } = data;
    if (!access_token || !refresh_token || !user?.id) throw new Error("Invalid session");
    const next = { access_token, refresh_token, login, user: { id: user.id, email: user.email },
      expires: expires_at * 1000 || Date.now() + expires_in * 1000 };
    env.localStorage.setItem(key, JSON.stringify(next));
    adopt(next);
  }

  async function send(path, options, token) {
    const headers = new Headers(options.headers);
    headers.set("apikey", supabaseKey);
    if (token) headers.set("Authorization", "Bearer " + token);
    const response = await env.fetch(supabaseUrl + path, { ...options, headers });
    if (!response.ok) {
      const error = new Error("Account request failed");
      error.status = response.status;
      const data = await response.json().catch(() => null);
      error.code = data?.error ?? data?.message;
      error.retry = data?.retry;
      if (path.startsWith("/storage/")) {
        if (/quota|storage full|entity too large/i.test(data?.message) ||
            ["StorageQuotaExceeded", "EntityTooLarge"].includes(data?.code)) error.name = "QuotaExceededError";
      }
      throw error;
    }
    return response;
  }

  function post(body, signal) {
    return {
      method: "POST", headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body), signal,
    };
  }

  async function sendCode(email, cancel) {
    const signal = cancel ? AbortSignal.any([controller.signal, cancel]) : controller.signal;
    signal.throwIfAborted();
    const browser = await device(env);
    const gate = "/functions/v1/gate/";
    for (let attempt = 0; ; attempt++) {
      signal.throwIfAborted();
      try {
        const response = await send(gate + "challenge", post({ device: browser }, signal));
        const { challenge, bits } = await response.json();
        const nonce = await solve(challenge, bits, signal, env.Worker);
        signal.throwIfAborted();
        return await send(gate + "start", post({ email, device: browser, challenge, nonce }, signal));
      } catch (error) {
        if (attempt || error.status !== 409 || error.code !== "challenge") throw error;
      }
    }
  }

  // A second tab may have rotated the refresh token while we waited.
  function refresh(stale, signal) {
    if (refreshing) return refreshing;
    async function rotate() {
      signal.throwIfAborted();
      const current = read();
      if (!current || current.login !== session.login) throw new Error("Session changed");
      if (current.access_token !== stale) return adopt(current);
      try {
        const response = await send("/auth/v1/token?grant_type=refresh_token",
          post({ refresh_token: current.refresh_token }, signal));
        const data = await response.json();
        signal.throwIfAborted();
        if (read()?.login !== current.login || data.user?.id !== current.user.id) throw new Error("Session changed");
        save(data, current.login);
      } catch (error) {
        if ([400, 401].includes(error.status) && read()?.refresh_token === current.refresh_token) {
          env.localStorage.removeItem(key);
          adopt(null);
        }
        throw error;
      }
    }
    const locks = env.navigator?.locks;
    refreshing = (locks ? locks.request(key, { signal }, rotate) : rotate()).finally(() => {
      if (!signal.aborted) refreshing = null;
    });
    return refreshing;
  }

  async function request(path, options = {}) {
    const signal = options.signal || controller.signal;
    if (!session) throw new Error("Signed out");
    if (session.expires <= Date.now() + 60000) await refresh(session.access_token, controller.signal);
    signal.throwIfAborted();
    const token = session.access_token;
    try {
      return await send(path, { ...options, signal }, token);
    } catch (error) {
      if (error.status !== 401) throw error;
      signal.throwIfAborted();
      await refresh(token, controller.signal);
      signal.throwIfAborted();
      return send(path, { ...options, signal }, session.access_token);
    }
  }

  return {
    events, request,
    get user() { return session?.user; },
    get login() { return session?.login; },
    get signal() { return controller.signal; },
    sendCode,
    async verify(email, token) {
      const { signal } = controller;
      const response = await send("/auth/v1/verify", post({ email, token, type: "email" }, signal));
      const data = await response.json();
      signal.throwIfAborted();
      save(data);
    },
    async usage() {
      const response = await request("/rest/v1/rpc/library_usage", post({}));
      return response.json();
    },
    async deleteAccount() {
      const { signal } = controller;
      await request("/functions/v1/account/delete", post({}));
      signal.throwIfAborted();
      if (read()?.login === session.login) env.localStorage.removeItem(key);
      adopt(null);
    },
    async signOut() {
      if (!session) return;
      const token = session.access_token;
      env.localStorage.removeItem(key);
      adopt(null);
      await send("/auth/v1/logout?scope=local", post({}), token);
    },
  };
}
