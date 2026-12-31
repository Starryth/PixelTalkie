// 生成 THIRD_PARTY_LICENSES.txt：程序里用到的每个依赖和它的许可原文。增减或升级依赖后重新运行：
//   node tools/licenses.mjs
// 个别包没有附带许可原文，补在 tools/licenses/ 里。
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const extra = (name) => join(root, "tools/licenses", name);
const BUILDS = [
  ["src-tauri", "x86_64-pc-windows-gnu"],
  ["src-tauri", "aarch64-pc-windows-gnullvm"],
  ["server", "x86_64-pc-windows-gnu"],
  ["server", "x86_64-unknown-linux-musl"],
];
/** 没有附带许可原文的包，用哪一份代替：补的文件，或者同一个项目里带了原文的包 */
const MISSING = {
  include_dir: extra("include_dir.txt"),
  include_dir_macros: extra("include_dir.txt"),
  "webview2-com": extra("webview2-rs.txt"),
  "webview2-com-macros": extra("webview2-rs.txt"),
  "webview2-com-sys": extra("webview2-rs.txt"),
  "alloc-stdlib": "alloc-no-stdlib",
  "asn1-rs-impl": "asn1-rs",
  is: "str0m",
  "str0m-proto": "str0m",
  "str0m-rust-crypto": "str0m",
  "str0m-wincrypto": "str0m",
  selectors: "cssparser",
};

/** 真正编进程序的包，不含只在编译和测试时用的 */
function crates(dir, target) {
  const json = execFileSync("cargo", ["metadata", "--locked", "--format-version", "1", "--filter-platform", target], { cwd: join(root, dir), maxBuffer: 1 << 28 });
  const { packages, resolve } = JSON.parse(json);
  const byId = new Map(packages.map((p) => [p.id, p]));
  const nodes = new Map(resolve.nodes.map((n) => [n.id, n]));
  const seen = new Set();
  const queue = [resolve.root];
  while (queue.length) {
    const id = queue.pop();
    if (seen.has(id)) continue;
    seen.add(id);
    for (const d of nodes.get(id).deps) if (d.dep_kinds.some((k) => k.kind === null)) queue.push(d.pkg);
  }
  // 没有 source 的是本项目自己的包
  return [...seen].map((id) => byId.get(id)).filter((p) => p.source).map((p) => ({ name: p.name, version: p.version, license: p.license, url: p.repository, dir: dirname(p.manifest_path) }));
}

/** 网页用到的包。Tailwind 只在编译时运行，但它的一部分样式会留在成品里 */
function modules() {
  const found = new Map();
  const visit = (name) => {
    if (found.has(name)) return;
    const dir = join(root, "node_modules", name);
    const p = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
    found.set(name, { name, version: p.version, license: p.license, url: (p.repository?.url ?? p.repository ?? "").replace(/^git\+/, ""), dir });
    Object.keys(p.dependencies ?? {}).forEach(visit);
  };
  Object.keys(JSON.parse(readFileSync(join(root, "package.json"), "utf8")).dependencies).forEach(visit);
  visit("tailwindcss");
  return [...found.values()];
}

const NAMED = /^(licen[sc]e|copying|unlicense|notice|copyright)/i;
/** 可以任选一种许可的，有 MIT 就只收 MIT 那份；必须同时遵守的全部收下 */
function files(p) {
  const all = readdirSync(p.dir, { withFileTypes: true }).filter((f) => f.isFile() && NAMED.test(f.name)).map((f) => f.name);
  // 有的包把原文统一放在 LICENSES 文件夹里，用许可的名字当文件名
  const folder = join(p.dir, "LICENSES");
  if (existsSync(folder)) all.push(...readdirSync(folder).map((f) => join("LICENSES", f)));
  const mit = all.filter((f) => /mit/i.test(f));
  const either = /\bOR\b|\//.test(p.license) && !/\bAND\b/.test(p.license);
  return (either && mit.length ? [...mit, ...all.filter((f) => /^(notice|copyright)/i.test(f))] : all).map((f) => join(p.dir, f));
}

const all = new Map();
for (const p of [...BUILDS.flatMap(([d, t]) => crates(d, t)), ...modules()]) all.set(`${p.name} ${p.version}`, p);
const byName = new Map([...all.values()].map((p) => [p.name, p]));

/** 同样的原文只印一遍 */
const texts = new Map();
const add = (who, file) => {
  const text = readFileSync(file, "utf8").replace(/^\uFEFF/, "").replace(/\r\n?/g, "\n").replace(/[ \t]+$/gm, "").trim();
  const key = text.replace(/\s+/g, " ");
  if (!texts.has(key)) texts.set(key, { text, who: new Set() });
  texts.get(key).who.add(who);
};
const problems = [];
for (const [title, p] of all) {
  let list = files(p);
  const other = MISSING[p.name];
  if (!list.length && other) list = existsSync(other) ? [other] : byName.has(other) ? files(byName.get(other)) : [];
  if (!list.length || !p.license) problems.push(title);
  list.forEach((f) => add(title, f));
}
if (problems.length) {
  console.error(`这些包找不到许可原文，请补到 tools/licenses/ 并写进 MISSING：\n  ${problems.join("\n  ")}`);
  process.exit(1);
}
add("WebView2 Loader (Microsoft Edge WebView2 SDK)", extra("WebView2Loader.txt"));
add("mingw-w64 runtime (Windows x64)", extra("mingw-w64-runtime.txt"));
add("winpthreads (Windows x64)", extra("winpthreads.txt"));
add("musl libc (Linux)", extra("musl.txt"));

const line = "=".repeat(78);
const sorted = [...all.values()].sort((a, b) => a.name.localeCompare(b.name, "en") || a.version.localeCompare(b.version, "en"));
const width = Math.max(...sorted.map((p) => p.name.length + p.version.length)) + 3;
const out = [
  "PixelTalkie 用到的第三方代码和许可原文",
  "由 tools/licenses.mjs 生成，不要手改。直接收进本项目的代码、字体和图标见 THIRD_PARTY_NOTICES.md。",
  "",
  "可以任选一种许可的，本软件按 MIT 使用（没有 MIT 的按附上的那份）。",
  "MPL-2.0 的包没有改动过，源代码在下面列出的网址。",
  "Rust 标准库由 The Rust Project Contributors 按 MIT 或 Apache-2.0 发布：https://github.com/rust-lang/rust",
  "",
  ...sorted.map((p) => `${`${p.name} ${p.version}`.padEnd(width)}${p.license}${p.url ? `  ${p.url}` : ""}`),
];
for (const { text, who } of [...texts.values()].sort((a, b) => b.who.size - a.who.size)) out.push("", line, [...who].sort((a, b) => a.localeCompare(b, "en")).join(", "), line, "", text);
writeFileSync(join(root, "THIRD_PARTY_LICENSES.txt"), out.join("\n") + "\n");
console.log(`${all.size} 个包，${texts.size} 份不同的许可原文`);
