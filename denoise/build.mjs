// 把 RNNoise 编译成 public/denoise.wasm。只有改了这个目录里的 C 代码才需要运行：
//   npm install --no-save @yowasp/clang && node denoise/build.mjs
// 模型权重 public/denoise.bin 是官方 0a8755f8 版模型，按 RNNoise 自己的权重文件格式存放
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { runClang } from "@yowasp/clang";

const here = new URL("./", import.meta.url);
const read = (dir) => Object.fromEntries(readdirSync(new URL(dir, here)).filter((f) => /\.[ch]$/.test(f)).map((f) => [f, readFileSync(new URL(dir + f, here), "utf8")]));
const lib = read("rnnoise/");
const files = { ...read("./"), rnnoise: { ...lib, x86: read("rnnoise/x86/") } };
const sources = ["glue.c", ...Object.keys(lib).filter((f) => f.endsWith(".c")).map((f) => `rnnoise/${f}`)];
const out = await runClang(
  ["clang", "--target=wasm32-wasip1", "-mexec-model=reactor", "-O3", "-ffast-math", "-fno-finite-math-only", "-msimd128", "-DUSE_WEIGHTS_FILE", "-DNDEBUG", "-I.", "-Irnnoise", "-w",
    "-Wl,--gc-sections,--strip-all,-z,stack-size=262144", ...sources, "-o", "denoise.wasm"],
  files,
);
writeFileSync(new URL("../public/denoise.wasm", here), out["denoise.wasm"]);
console.log("denoise.wasm", out["denoise.wasm"].length, "字节，需要", JSON.stringify(WebAssembly.Module.imports(new WebAssembly.Module(out["denoise.wasm"])).map((i) => i.name)));
