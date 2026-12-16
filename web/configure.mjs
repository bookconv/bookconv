import { readFileSync, writeFileSync } from "node:fs";

const [url, key] = process.argv.slice(2);
function invalid() {
  console.error("Expected an HTTPS project origin and a publishable or anon key.");
  process.exit(1);
}
let origin;
try {
  const parsed = new URL(url);
  if (parsed.protocol !== "https:" || parsed.username || parsed.password ||
      !/^([a-z0-9.-]+|\[[a-f0-9:]+\])$/i.test(parsed.hostname) ||
      parsed.href !== parsed.origin + "/" || !/^https:\/\/[^/?#\s]+\/?$/i.test(url)) invalid();
  origin = parsed.origin;
} catch { invalid(); }

if (!key || key.startsWith("sb_secret_")) invalid();
if (!/^sb_publishable_[\w-]+$/.test(key)) {
  if (!/^[\w-]+\.[\w-]+\.[\w-]+$/.test(key)) invalid();
  try {
    const payload = JSON.parse(Buffer.from(key.split(".")[1], "base64url"));
    if (payload.role !== "anon") invalid();
  } catch { invalid(); }
}

const index = new URL("./public/index.html", import.meta.url);
const config = new URL("./public/config.js", import.meta.url);
const html = readFileSync(index, "utf8");
const directive = /connect-src 'self'(?: https:\/\/[^";\s]+)?(?=[";])/;
if (!directive.test(html)) throw new Error("Unexpected connect-src directive");
writeFileSync(index, html.replace(directive, () => "connect-src 'self' " + origin));
writeFileSync(config, `// Publishable (anon) key only. The service key must never go here.
export default { supabaseUrl: ${JSON.stringify(origin)}, supabaseKey: ${JSON.stringify(key)} };
`);
