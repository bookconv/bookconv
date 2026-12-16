import { createAccount } from "./account.js";
import { startSync } from "./sync.js";
import * as library from "./library.js";

export function setupAccount(onChange) {
  const account = createAccount();
  if (!account) return null;

  const $ = id => document.getElementById(id);
  const dialog = $("account-dialog");
  const email = $("account-email");
  const code = $("account-code");
  const submit = $("account-submit");
  const resend = $("resend");
  const message = $("account-message");
  const status = text => { $("sync-status").textContent = text; };
  const privacy = document.querySelector(".privacy span");
  const intro = document.querySelector('[data-page="converter"] .lede');
  const online = document.querySelector(".online");
  const detail = $("sync-detail");
  const original = [privacy, intro, online, detail].map(node => node.textContent);
  let busy = false;
  let available = 0;
  let timer;

  function countdown() {
    clearTimeout(timer);
    const seconds = Math.ceil((available - Date.now()) / 1000);
    resend.disabled = busy || seconds > 0;
    resend.textContent = seconds > 0 ? "Resend in " + seconds + " s" : "Resend code";
    if (seconds > 0) timer = setTimeout(countdown, 1000);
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
    $("manage-account").textContent = $("account-title").textContent = user ? "Sign out" : "Sign in";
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

  $("account").onclick = $("manage-account").onclick = event => {
    event.currentTarget.focus();
    dialog.showModal();
    (account.user ? $("account-close") : code.disabled ? email : code).focus();
  };
  $("account-close").onclick = () => dialog.close();
  email.oninput = () => {
    codeStep(false);
    message.textContent = "";
  };

  async function authenticate(verify) {
    if (busy || !email.reportValidity()) return;
    busy = submit.disabled = email.readOnly = code.readOnly = true;
    resend.disabled = true;
    message.textContent = verify ? "Signing in…" : "Sending code…";
    try {
      if (verify) {
        await account.verify(email.value, code.value);
      } else {
        await account.sendCode(email.value);
        available = Date.now() + 60000;
        codeStep(true);
        message.textContent = "Code sent. Check your email.";
        code.focus();
      }
    } catch {
      message.textContent = !navigator.onLine ? "Offline" : verify
        ? "Could not sign in. Check the code and try again." : "Could not send a code. Try again.";
      (verify ? code : email).focus();
    } finally {
      busy = submit.disabled = email.readOnly = code.readOnly = false;
      countdown();
    }
  }
  $("sign-in").onsubmit = event => {
    event.preventDefault();
    authenticate(!code.disabled);
  };
  resend.onclick = () => authenticate(false);

  $("sign-out").onsubmit = async event => {
    event.preventDefault();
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
