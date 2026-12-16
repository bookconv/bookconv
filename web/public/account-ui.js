import { createAccount } from "./account.js";
import { startSync } from "./sync.js";
import * as library from "./library.js";

export function setupAccount(onChange, formatBytes) {
  const account = createAccount();
  if (!account) return null;

  const $ = id => document.getElementById(id);
  const dialog = $("account-dialog");
  const email = $("account-email");
  const code = $("account-code");
  const submit = $("account-submit");
  const resend = $("resend");
  const retry = $("account-retry");
  const signOut = $("sign-out").querySelector("button");
  const message = $("account-message");
  const status = text => { $("sync-status").textContent = text; };
  const privacy = document.querySelector(".privacy span");
  const intro = document.querySelector('[data-page="converter"] .lede');
  const online = document.querySelector(".online");
  const detail = $("sync-detail");
  const original = [privacy, intro, online, detail].map(node => node.textContent);
  let busy = false;
  let available = 0;
  let blockedUntil = 0;
  let check;
  let timer;

  function countdown() {
    clearTimeout(timer);
    const seconds = Math.ceil((available - Date.now()) / 1000);
    const minutes = Math.ceil((blockedUntil - Date.now()) / 60000);
    const text = minutes > 0 ? "Try again in " + minutes + " min" : "";
    if (retry.textContent !== text) retry.textContent = text;
    submit.disabled = busy || (code.disabled && minutes > 0);
    resend.disabled = busy || seconds > 0 || minutes > 0;
    resend.textContent = seconds > 0 ? "Resend in " + seconds + " s" : "Resend code";
    if (dialog.open && (seconds > 0 || minutes > 0)) timer = setTimeout(countdown, 1000);
  }

  function codeStep(sent) {
    $("code-field").hidden = code.disabled = resend.hidden = !sent;
    submit.textContent = sent ? "Sign in" : "Send code";
    code.value = "";
  }

  function render() {
    const user = account.user;
    $("account").hidden = $("sync-panel").hidden = false;
    $("account").querySelector("span").textContent = user ? "Account" : "Sign in";
    $("manage-account").textContent = user ? "Account" : "Sign in";
    $("account-title").textContent = user ? "Account" : "Sign in or create an account";
    blockedUntil = available = 0;
    retry.textContent = "";
    $("sign-in").hidden = !!user;
    $("sign-out").hidden = $("sync-now").hidden = !user;
    $("account-address").textContent = user?.email || "";
    $("remove-copies").checked = false;
    message.textContent = email.value = "";
    codeStep(false);
    status("");
    if (user) {
      privacy.textContent = "Library books sync to your account";
      intro.textContent = "Conversion stays on your device. New Library books are stored in your account.";
      online.textContent = "Local conversion";
      detail.textContent = "New books are stored in " + user.email + ".";
    } else {
      [privacy.textContent, intro.textContent, online.textContent, detail.textContent] = original;
    }
  }

  async function showUsage() {
    const usage = $("account-usage");
    const { signal } = account;
    usage.textContent = "Checking storage…";
    try {
      const { books, max_books, bytes, max_bytes } = await account.usage();
      if (!signal.aborted) usage.textContent =
        `${books} of ${max_books} books, ${formatBytes(bytes)} of ${formatBytes(max_bytes)}`;
    } catch {
      if (!signal.aborted) usage.textContent = "Storage usage unavailable.";
    }
  }

  $("account").onclick = $("manage-account").onclick = event => {
    event.currentTarget.focus();
    dialog.showModal();
    if (account.user) showUsage();
    countdown();
    (account.user ? $("account-close") : code.disabled ? email : code).focus();
  };
  $("account-close").onclick = $("account-privacy").querySelector("a").onclick = () => dialog.close();
  dialog.onclose = () => {
    clearTimeout(timer);
    check?.abort();
    message.textContent = "";
  };
  email.oninput = () => {
    codeStep(false);
    countdown();
    message.textContent = "";
  };

  async function authenticate(verify) {
    if (busy || (!verify && Date.now() < blockedUntil) || !email.reportValidity()) return;
    busy = submit.disabled = email.readOnly = code.readOnly = true;
    resend.disabled = true;
    message.textContent = verify ? "Signing in…" : "Checking your browser…";
    try {
      if (verify) {
        await account.verify(email.value, code.value);
      } else {
        check = new AbortController();
        await account.sendCode(email.value, check.signal);
        check.signal.throwIfAborted();
        available = Date.now() + 60000;
        codeStep(true);
        message.textContent = "Code sent. Check your email.";
        code.focus();
      }
    } catch (error) {
      if (!dialog.open || error.name === "AbortError") return;
      if (!verify && [429, 503].includes(error.status)) {
        blockedUntil = Date.now() + (error.retry || 60) * 1000;
        message.textContent = "";
      } else {
        message.textContent = !navigator.onLine ? "Offline" : verify
          ? "Could not sign in. Check the code and try again." : "Could not send a code. Try again.";
      }
      (code.disabled ? email : code).focus();
    } finally {
      check = null;
      busy = submit.disabled = email.readOnly = code.readOnly = false;
      countdown();
    }
  }
  $("sign-in").onsubmit = event => {
    event.preventDefault();
    authenticate(!code.disabled);
  };
  resend.onclick = () => authenticate(false);

  const removeAccount = $("delete-account");
  removeAccount.onclick = async () => {
    const owner = account.user.id;
    if (!confirm("Delete your account and synced books from the server for good? Copies in this browser will stay.")) return;
    removeAccount.disabled = signOut.disabled = true;
    $("account-close").focus();
    message.textContent = "Deleting account…";
    try {
      await account.deleteAccount();
      await library.release(owner);
    } catch {
      if (account.user) message.textContent = "Could not delete your account. Try again.";
      else status("Could not update local copies.");
    } finally {
      removeAccount.disabled = signOut.disabled = false;
    }
  };

  $("sign-out").onsubmit = async event => {
    event.preventDefault();
    if (signOut.disabled) return;
    const owner = account.user.id;
    const remove = $("remove-copies").checked;
    const logout = account.signOut().catch(() => {
      if (account.user) message.textContent = "Could not sign out.";
      else status("Signed out here. Could not reach the server.");
    });
    if (remove && !account.user) {
      try { await library.forget(owner); }
      catch { status("Could not remove local copies."); }
    }
    await logout;
  };

  account.events.addEventListener("change", () => {
    dialog.close();
    render();
    onChange();
  });
  render();
  const sync = startSync(account, status);
  $("sync-now").onclick = sync;
  return { get owner() { return account.user?.id; }, sync };
}
