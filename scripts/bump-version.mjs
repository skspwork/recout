#!/usr/bin/env node
// Bump the app version in all three files that MUST stay in sync, or the
// updater misjudges what's newer (spec §14.4):
//   package.json · src-tauri/tauri.conf.json · src-tauri/Cargo.toml
//
// Usage:  node scripts/bump-version.mjs 1.2.3
//         node scripts/bump-version.mjs patch|minor|major
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const arg = process.argv[2];
if (!arg) {
  console.error("usage: node scripts/bump-version.mjs <x.y.z|patch|minor|major>");
  process.exit(1);
}

const pkgPath = join(root, "package.json");
const confPath = join(root, "src-tauri", "tauri.conf.json");
const cargoPath = join(root, "src-tauri", "Cargo.toml");

const pkg = JSON.parse(readFileSync(pkgPath, "utf8"));
const current = pkg.version;

function computeNext(cur, spec) {
  if (/^\d+\.\d+\.\d+$/.test(spec)) return spec;
  const [maj, min, pat] = cur.split(".").map(Number);
  if (spec === "major") return `${maj + 1}.0.0`;
  if (spec === "minor") return `${maj}.${min + 1}.0`;
  if (spec === "patch") return `${maj}.${min}.${pat + 1}`;
  throw new Error(`invalid version/bump: ${spec}`);
}

const next = computeNext(current, arg);
console.log(`bumping ${current} -> ${next}`);

// package.json — preserve formatting via JSON round-trip + trailing newline.
pkg.version = next;
writeFileSync(pkgPath, JSON.stringify(pkg, null, 2) + "\n");

// tauri.conf.json
const conf = JSON.parse(readFileSync(confPath, "utf8"));
conf.version = next;
writeFileSync(confPath, JSON.stringify(conf, null, 2) + "\n");

// Cargo.toml — only the first `version = "..."` under [package]. A targeted
// regex avoids reformatting the whole manifest.
let cargo = readFileSync(cargoPath, "utf8");
const pkgSection = cargo.match(/\[package\][\s\S]*?(?=\n\[)/);
if (!pkgSection) throw new Error("could not find [package] in Cargo.toml");
const replaced = pkgSection[0].replace(
  /^version = "[^"]*"/m,
  `version = "${next}"`,
);
cargo = cargo.replace(pkgSection[0], replaced);
writeFileSync(cargoPath, cargo);

console.log("updated package.json, tauri.conf.json, Cargo.toml");
console.log(`next: git commit -am "release v${next}" && git tag v${next} && git push --follow-tags`);
