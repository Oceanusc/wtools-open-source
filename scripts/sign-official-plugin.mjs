import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const SIGNATURE_FILE = "wtools-official.sig";
const SIGNING_DOMAIN = Buffer.from("wtools-official-v1\0", "utf8");

function usage() {
  console.error("Usage: node scripts/sign-official-plugin.mjs <plugin-dir> [--key <private-key.pem>]");
  process.exit(1);
}

const args = process.argv.slice(2);
let pluginDir = null;
let keyPath = null;

for (let i = 0; i < args.length; i += 1) {
  if (args[i] === "--key") {
    keyPath = args[i + 1] ?? usage();
    i += 1;
  } else if (!pluginDir && !args[i].startsWith("-")) {
    pluginDir = args[i];
  } else {
    usage();
  }
}

if (!pluginDir) {
  usage();
}

const resolvedDir = path.resolve(pluginDir);
if (!fs.existsSync(resolvedDir) || !fs.statSync(resolvedDir).isDirectory()) {
  console.error(`Plugin directory not found: ${resolvedDir}`);
  process.exit(1);
}

let privateKeyPem = process.env.WTOOLS_SIGNING_PRIVATE_KEY?.trim();
if (!privateKeyPem) {
  const resolvedKeyPath = keyPath
    ? path.resolve(keyPath)
    : path.join(os.homedir(), ".wtools-official-signing.pem");
  if (!fs.existsSync(resolvedKeyPath)) {
    console.error(`Private key not found: ${resolvedKeyPath}`);
    process.exit(1);
  }
  privateKeyPem = fs.readFileSync(resolvedKeyPath, "utf8");
}

function collectFiles(root, current = root, out = []) {
  for (const entry of fs.readdirSync(current, { withFileTypes: true })) {
    const fullPath = path.join(current, entry.name);
    if (entry.isDirectory()) {
      collectFiles(root, fullPath, out);
    } else if (entry.isFile()) {
      const rel = path.relative(root, fullPath).split(path.sep).join("/");
      if (rel !== SIGNATURE_FILE) {
        out.push({ rel, fullPath });
      }
    }
  }
  return out;
}

function u64be(value) {
  const buf = Buffer.allocUnsafe(8);
  buf.writeBigUInt64BE(BigInt(value), 0);
  return buf;
}

const files = collectFiles(resolvedDir).sort((a, b) =>
  Buffer.compare(Buffer.from(a.rel, "utf8"), Buffer.from(b.rel, "utf8"))
);

const hash = crypto.createHash("sha256");
for (const file of files) {
  const relBytes = Buffer.from(file.rel, "utf8");
  const content = fs.readFileSync(file.fullPath);
  hash.update(u64be(relBytes.length));
  hash.update(relBytes);
  hash.update(u64be(content.length));
  hash.update(content);
}

const digest = hash.digest();
const message = Buffer.concat([SIGNING_DOMAIN, digest]);
const signature = crypto.sign(null, message, privateKeyPem).toString("base64");

fs.writeFileSync(path.join(resolvedDir, SIGNATURE_FILE), `${signature}\n`, "utf8");
console.log(`Signed ${resolvedDir} -> ${SIGNATURE_FILE}`);
