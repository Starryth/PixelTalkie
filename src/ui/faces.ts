// 所有头像的图样。每个头像是 14×14 格，和界面其他部分用同一套画法：一个字母一种颜色，点是透明。
// 要加新头像，照着写 14 行、每行 14 个字符，再起一个没用过的编号就行。编号会发给朋友，定了以后不要改。

import type { Key } from "../lib/lang";

export type Group = "people" | "animals" | "roles";
export type Face = {
  id: string;
  name: Key;
  group: Group;
  /** 每种颜色一条路径，按顺序叠起来 */
  layers: [color: string, d: string][];
  /** 说话时张开的嘴（2×2 格）左上角在哪里；静音时口罩也以它为准 */
  mouth: [x: number, y: number];
  /** 张嘴时露出的颜色 */
  gape?: string;
};

const r = (x: number, y: number, w: number, h: number) => `M${x} ${y}h${w}v${h}h-${w}z`;

/** 各个图样共用的颜色：眼睛、白、嘴 */
const SHARED = { k: "#23271f", w: "#f6f3e6", m: "#8c3f35" };

function draw(rows: string, colors: Record<string, string>): Face["layers"] {
  const lines = rows.trim().split(/\s+/);
  // 跳起来时下面会露出一格，把最底下一行多画一遍
  lines.push(lines[13]);
  const all: Record<string, string> = { ...SHARED, ...colors };
  const paths = new Map<string, string>();
  lines.forEach((line, y) => {
    for (const run of line.matchAll(/([a-z])\1*/g)) paths.set(run[1], (paths.get(run[1]) ?? "") + r(run.index, y, run[0].length, 1));
  });
  return [...paths].map(([c, d]) => [all[c], d]);
}

// ---------- 人物：由发型、肤色、耳机和配饰拼出来 ----------

export const SKIN = ["#f3c9a0", "#e8b387", "#cd9364", "#f8dcc2"];
export const HAIR = ["#3a2a24", "#74452a", "#cf9440", "#30343f", "#9a9fa8", "#a8472f"];
/** 耳机和衣服的颜色 */
export const GEAR = ["#4c7ce0", "#e06b45", "#2f9f8c", "#c9589c", "#8864d6", "#d79f24", "#5f9238"];

/** 每种发型是几个方块，坐标以头像左上角为原点；头在 (3,4) 到 (10,11)。前八种也用来按昵称自动捏人，顺序不要动 */
const CUTS = [
  r(3, 3, 8, 2) + r(3, 5, 1, 1) + r(10, 5, 1, 1),
  r(3, 3, 8, 3) + r(3, 6, 2, 1) + r(10, 6, 1, 1),
  r(3, 3, 8, 2) + r(3, 5, 1, 7) + r(10, 5, 1, 7),
  r(3, 3, 8, 2) + r(3, 2, 1, 1) + r(5, 2, 1, 1) + r(7, 2, 1, 1) + r(9, 2, 1, 1) + r(4, 5, 1, 1) + r(7, 5, 2, 1),
  r(3, 3, 8, 2) + r(7, 5, 4, 1) + r(10, 6, 1, 1),
  r(3, 3, 8, 2) + r(3, 5, 4, 1) + r(3, 6, 1, 2),
  r(4, 3, 6, 1) + r(3, 4, 8, 1),
  r(3, 3, 8, 2) + r(1, 1, 3, 3) + r(10, 1, 3, 3) + r(3, 5, 1, 2) + r(10, 5, 1, 2),
];
export const CUT_COUNT = CUTS.length;

const HEADSET = r(4, 2, 6, 1) + r(2, 3, 2, 1) + r(10, 3, 2, 1) + r(2, 4, 1, 2) + r(11, 4, 1, 2) + r(1, 6, 2, 4) + r(11, 6, 2, 4);
/** 戴帽子时头顶那条被帽子盖住 */
const CUPS = r(1, 6, 2, 4) + r(11, 6, 2, 4);
const EYES = r(5, 7, 1, 2) + r(8, 7, 1, 2);

type Parts = { skin: string; hair: string; gear: string; cut: number | string; behind?: Face["layers"]; extra?: Face["layers"]; top?: Face["layers"]; headset?: string; eyes?: boolean };

export function person(p: Parts): Face["layers"] {
  return [
    ...(p.behind ?? []),
    [p.gear, r(2, 13, 10, 2) + r(4, 12, 6, 1)],
    [p.skin, r(3, 4, 8, 8)],
    [p.hair, typeof p.cut === "number" ? CUTS[p.cut] : p.cut],
    ...(p.extra ?? []),
    ...(p.eyes === false ? [] : ([[SHARED.k, EYES]] as Face["layers"])),
    [p.gear, p.headset ?? HEADSET],
    ...(p.top ?? []),
    [SHARED.m, r(6, 10, 2, 1)],
  ];
}

const human = (id: string, name: Key, p: Parts): Face => ({ id, name, group: "people", layers: person(p), mouth: [6, 10] });

const PEOPLE: Face[] = [
  human("short", "短发", { skin: SKIN[0], hair: HAIR[0], gear: GEAR[0], cut: 0 }),
  human("long", "长发", { skin: SKIN[3], hair: HAIR[1], gear: GEAR[3], cut: 2 }),
  human("buns", "双丸子", { skin: SKIN[0], hair: HAIR[3], gear: GEAR[4], cut: 7 }),
  human("spiky", "刺猬头", { skin: SKIN[1], hair: HAIR[2], gear: GEAR[2], cut: 3 }),
  human("glasses", "眼镜", {
    skin: SKIN[3],
    hair: HAIR[5],
    gear: GEAR[6],
    cut: 0,
    extra: [["#ffffff", r(4, 7, 2, 2) + r(8, 7, 2, 2)], ["#33415e", r(3, 6, 8, 1) + r(4, 9, 2, 1) + r(8, 9, 2, 1) + r(6, 7, 2, 1) + r(3, 7, 1, 2) + r(10, 7, 1, 2)]],
  }),
  human("shades", "墨镜", { skin: SKIN[2], hair: HAIR[3], gear: GEAR[5], cut: 6, eyes: false, extra: [["#1c1f26", r(3, 7, 8, 1) + r(4, 8, 2, 1) + r(8, 8, 2, 1)], ["#6d7d92", r(4, 7, 1, 1) + r(8, 7, 1, 1)]] }),
  human("cap", "鸭舌帽", { skin: SKIN[0], hair: HAIR[1], gear: GEAR[0], cut: r(3, 5, 1, 2) + r(10, 5, 1, 2), headset: CUPS, extra: [["#d2473a", r(4, 1, 6, 1) + r(3, 2, 8, 3)], ["#f6f3e6", r(6, 2, 2, 2)], ["#a83428", r(2, 5, 10, 1)]] }),
  human("beanie", "毛线帽", { skin: SKIN[3], hair: HAIR[5], gear: GEAR[5], cut: r(3, 6, 1, 2) + r(10, 6, 1, 2), headset: CUPS, extra: [["#3f8f7f", r(4, 1, 6, 1) + r(3, 2, 8, 2)], ["#f6f3e6", r(6, 0, 2, 1) + r(3, 4, 8, 2)], ["#cfd8c4", r(4, 4, 1, 2) + r(6, 4, 1, 2) + r(8, 4, 1, 2) + r(10, 4, 1, 2)]] }),
  human("beard", "大胡子", { skin: SKIN[1], hair: HAIR[1], gear: GEAR[2], cut: CUTS[0] + r(3, 9, 8, 3) }),
  human("afro", "爆炸头", { skin: SKIN[2], hair: HAIR[0], gear: GEAR[1], cut: CUTS[0], behind: [[HAIR[0], r(4, 0, 6, 1) + r(2, 1, 10, 1) + r(1, 2, 12, 5)]], headset: CUPS }),
  human("ponytail", "马尾", { skin: SKIN[0], hair: HAIR[2], gear: GEAR[3], cut: 4, behind: [[HAIR[2], r(11, 1, 2, 3) + r(12, 4, 2, 7)]] }),
  human("bob", "齐刘海", { skin: SKIN[3], hair: HAIR[3], gear: GEAR[1], cut: r(3, 3, 8, 3) + r(3, 6, 1, 6) + r(10, 6, 1, 6), behind: [[HAIR[3], r(2, 5, 10, 6)]] }),
  human("granny", "银发奶奶", { skin: SKIN[3], hair: "#c3c7cf", gear: GEAR[4], cut: CUTS[0], behind: [["#c3c7cf", r(5, 0, 4, 2)]], extra: [["#ffffff", r(4, 7, 2, 2) + r(8, 7, 2, 2)], ["#c98f2c", r(4, 9, 2, 1) + r(8, 9, 2, 1) + r(6, 7, 2, 1) + r(3, 7, 1, 2) + r(10, 7, 1, 2)]] }),
  human("braids", "麻花辫", { skin: SKIN[0], hair: HAIR[5], gear: GEAR[6], cut: CUTS[5] + r(10, 5, 1, 2), behind: [[HAIR[5], r(1, 10, 2, 3) + r(11, 10, 2, 3)]], extra: [["#e59a78", r(4, 9, 1, 1) + r(9, 9, 1, 1)]] }),
  human("catears", "猫耳耳机", { skin: SKIN[3], hair: "#6f5fb8", gear: "#ec7fb0", cut: 2, top: [["#ec7fb0", r(3, 0, 1, 1) + r(3, 1, 2, 2) + r(10, 0, 1, 1) + r(9, 1, 2, 2)], ["#fbd3e4", r(4, 2, 1, 1) + r(9, 2, 1, 1)]] }),
  human("angel", "小天使", { skin: SKIN[3], hair: "#e8c25a", gear: "#f6f3e6", cut: 0, top: [["#ffd84f", r(4, 0, 6, 1)]] }),
];

// ---------- 动物和角色：一格一格画的 ----------

const pixel = (group: Group, id: string, name: Key, colors: Record<string, string>, rows: string, more: Partial<Face> = {}): Face => ({ id, name, group, layers: draw(rows, colors), mouth: [6, 10], ...more });

const CAT = `
  ..ff......ff..
  ..fpf....fpf..
  ..fppggggppf..
  ..gfffddfffg..
  ..gffdffdffg..
  ..gffffffffg..
  .ggffffffffgg.
  .ggffeffeffgg.
  .ggffeffeffgg.
  .ggwwwnnwwwgg.
  ...wwwmmwww...
  ...fwwwwwwf...
  ....gggggg....
  ..ffffwwffff..`;
const DOG = `
  ..............
  ..ff......ff..
  ..fffggggfff..
  ..gffffffffg..
  ..gffffffffg..
  ..gfwwffwwfg..
  .ggffffffffgg.
  .ggffeffeffgg.
  .ggwfeffefwgg.
  .ggwwwnnwwwgg.
  ...wwwmmwww...
  ...wwwwwwww...
  ....gggggg....
  ..ffffwwffff..`;
const BEAR = `
  ..............
  ..fff....fff..
  ..fdfggggfdf..
  ..gffffffffg..
  ..gffffffffg..
  ..gffffffffg..
  .ggffffffffgg.
  .ggffkffkffgg.
  .ggffkffkffgg.
  .ggfllnnllfgg.
  ...fllmmllf...
  ...ffllllff...
  ....gggggg....
  ..ffffllffff..`;

const ANIMALS: Face[] = [
  pixel("animals", "cat", "橘猫", { f: "#e8964a", d: "#b8632a", p: "#f7c3a6", e: "#23271f", n: "#c2564a", g: GEAR[2] }, CAT),
  pixel("animals", "blackcat", "黑猫", { f: "#3b3f4e", d: "#2b2e3a", p: "#8a5a6b", e: "#ffd84f", n: "#d98a94", w: "#555a6d", m: "#23262f", g: GEAR[4] }, CAT),
  pixel("animals", "shiba", "柴犬", { f: "#d98f45", e: "#23271f", n: "#23271f", g: GEAR[0] }, DOG),
  pixel("animals", "husky", "哈士奇", { f: "#5d6a7c", e: "#3f9be0", n: "#23271f", g: GEAR[1] }, DOG),
  pixel("animals", "fox", "狐狸", { f: "#e2703a", d: "#3a2a24", n: "#23271f", g: GEAR[6] }, `
  ..f........f..
  ..ff......ff..
  ..fdfggggfdf..
  ..gffffffffg..
  ..gffffffffg..
  ..gffffffffg..
  .ggffffffffgg.
  .ggwfkffkfwgg.
  .ggwwkffkwwgg.
  .ggwwwnnwwwgg.
  ...wwwmmwww...
  ....wwwwww....
  ....gggggg....
  ..ffffwwffff..`),
  pixel("animals", "panda", "熊猫", { b: "#2b2e33", e: "#ffffff", n: "#2b2e33", g: GEAR[6] }, `
  ..............
  ..bbb....bbb..
  ..bbbggggbbb..
  ..gwwwwwwwwg..
  ..gwwwwwwwwg..
  ..gwwwwwwwwg..
  .ggwbbwwbbwgg.
  .ggbbewwebbgg.
  .ggbbbwwbbbgg.
  .ggwwwnnwwwgg.
  ...wwwmmwww...
  ...wwwwwwww...
  ....gggggg....
  ..bbbbbbbbbb..`),
  pixel("animals", "bear", "棕熊", { f: "#96633d", d: "#6e4529", l: "#d8b183", n: "#23271f", g: GEAR[5] }, BEAR),
  pixel("animals", "polar", "北极熊", { f: "#eef2f2", d: "#b9c9d2", l: "#ffffff", n: "#2b3440", g: GEAR[0] }, BEAR),
  pixel("animals", "koala", "考拉", { f: "#9aa3ad", p: "#e7c3c6", l: "#d3d9dd", n: "#33373f", g: GEAR[3] }, `
  ..............
  .ff........ff.
  fffp.gggg.pfff
  ffppffffffppff
  fffpffffffpfff
  .ffffffffffff.
  .ggffffffffgg.
  .ggfkfnnfkfgg.
  .ggfkfnnfkfgg.
  .ggfffnnfffgg.
  ...lllmmlll...
  ...llllllll...
  ....gggggg....
  ..ffffllffff..`),
  pixel("animals", "rabbit", "兔子", { p: "#f4b4bd", n: "#d9707f", g: GEAR[3] }, `
  ...ww....ww...
  ...wp....pw...
  ...wpggggpw...
  ..gwpwwwwpwg..
  ..gwwwwwwwwg..
  ..gwwwwwwwwg..
  .ggwwwwwwwwgg.
  .ggwwkwwkwwgg.
  .ggwwkwwkwwgg.
  .ggppwnnwppgg.
  ...wwwmmwww...
  ...wwwwwwww...
  ....gggggg....
  ..wwwwwwwwww..`),
  pixel("animals", "frog", "青蛙", { f: "#5fa845", l: "#dce8a4", p: "#e88f7d", g: GEAR[1] }, `
  ..............
  ..fff....fff..
  .fwkfggggfkwf.
  .fwkffffffkwf.
  .ffffffffffff.
  .ffffffffffff.
  .ggffffffffgg.
  .ggffffffffgg.
  .ggpffffffpgg.
  .ggfmmmmmmfgg.
  ...ffllllff...
  ...llllllll...
  ....gggggg....
  ..ffllllllff..`, { mouth: [6, 9] }),
  pixel("animals", "penguin", "企鹅", { b: "#32405c", o: "#f0a030", g: GEAR[1] }, `
  ..............
  ..............
  ....gggggg....
  ..ggbbbbbbgg..
  ..gbbbbbbbbg..
  ..gbwwbbwwbg..
  .ggwwwwwwwwgg.
  .ggwwkwwkwwgg.
  .ggwwkwwkwwgg.
  .ggwwoooowwgg.
  ...wwwoowww...
  ...bwwwwwwb...
  ....gggggg....
  ..bbwwwwwwbb..`),
  pixel("animals", "tiger", "老虎", { f: "#ee9a35", b: "#3a2a24", n: "#c2564a", g: GEAR[0] }, `
  ..............
  ..ff......ff..
  ..fwfggggfwf..
  ..gffbffbffg..
  ..gfffbbfffg..
  ..gfffbbfffg..
  .ggbffffffbgg.
  .ggffkffkffgg.
  .ggbfkffkfbgg.
  .ggwwwnnwwwgg.
  ...bwwmmwwb...
  ...ffwwwwff...
  ....gggggg....
  ..ffbffffbff..`),
  pixel("animals", "pig", "小猪", { p: "#f2aab0", d: "#e07f8c", n: "#a34a58", g: GEAR[2] }, `
  ..............
  ..pp......pp..
  ..pdpggggpdp..
  ..gppppppppg..
  ..gppppppppg..
  ..gppppppppg..
  .ggppkppkppgg.
  .ggppkppkppgg.
  .ggppddddppgg.
  .ggppnddnppgg.
  ...pppmmppp...
  ...pppppppp...
  ....gggggg....
  ..pppppppppp..`),
  pixel("animals", "monkey", "猴子", { f: "#7d4e2f", l: "#edc299", n: "#a86a45", g: GEAR[5] }, `
  ..............
  ..............
  ....gggggg....
  ..ggffffffgg..
  ..gffffffffg..
  ..gfllffllfg..
  .ggfllllllfgg.
  .ggflkllklfgg.
  .ggflkllklfgg.
  .ggfllnnllfgg.
  ...lllmmlll...
  ...llllllll...
  ....gggggg....
  ..ffffllffff..`),
  pixel("animals", "chick", "小鸡", { y: "#f7d046", o: "#ee8a2c", p: "#f2a07c", g: GEAR[4] }, `
  ......yy......
  .....yy.......
  ....gggggg....
  ..ggyyyyyygg..
  ..gyyyyyyyyg..
  ..gyyyyyyyyg..
  .ggyyyyyyyygg.
  .ggyykyykyygg.
  .ggyykyykyygg.
  .ggppyooyppgg.
  ...yyyooyyy...
  ...yyyyyyyy...
  ....gggggg....
  ..yyyyyyyyyy..`),
  pixel("animals", "unicorn", "独角兽", { h: "#b48be8", i: "#f48fb8", y: "#ffd84f", s: "#f7e3ec", n: "#c98aa4", g: GEAR[0] }, `
  ......yy......
  ..ww..yy..ww..
  ..wwggyyggww..
  ..ghhhiihhhg..
  ..ghhiiwhwwg..
  ..ghiwwwwwwg..
  .gghwwwwwwwgg.
  .ggiwkwwkwwgg.
  .gghwkwwkwwgg.
  .ggissssssigg.
  ...ssnmmnss...
  ...ssssssss...
  ....gggggg....
  ..hhwwwwwwii..`),
  pixel("animals", "octopus", "章鱼", { o: "#d9607a", d: "#b3435f", p: "#f4a8b6", g: GEAR[2] }, `
  ....gggggg....
  ...goooooog...
  ..goooooooog..
  ..gooooooopg..
  ..goooooooog..
  .ggoooooooogg.
  .ggookookoogg.
  .ggookookoogg.
  .ggppoooopogg.
  ...ooommooo...
  ..oooooooooo..
  .oodoodoodooo.
  .oo.oo.oo.oo..
  oo..oo.oo..oo.`, { mouth: [6, 9] }),
];

const ROLES: Face[] = [
  pixel("roles", "robot", "机器人", { a: "#aeb9c4", d: "#6f7d8b", b: "#1c2a33", c: "#5fe3e0", r: "#e2574c", g: GEAR[1] }, `
  ......rr......
  ......dd......
  ..aaaaaaaaaa..
  ..awaaaaaaaa..
  ..aaaaaaaaaa..
  ..abbbbbbbba..
  .gabbbbbbbbag.
  .gabbcbbcbbag.
  .gabbcbbcbbag.
  .gabbbbbbbbag.
  ..abbbccbbba..
  ..aaaaaaaaaa..
  .....dddd.....
  ..aaaaddaaaa..`, { gape: "#5fe3e0" }),
  pixel("roles", "ghost", "幽灵", { p: "#f4b4bd", g: GEAR[4], w: "#f3f4fb", l: "#cfd4ea" }, `
  ..............
  ....gggggg....
  ..ggwwwwwwgg..
  ..gwwwwwwwwg..
  ..gwwwwwwwwg..
  ..gwwkwwkwwg..
  .ggwwkwwkwwgg.
  .ggwwkwwkwwgg.
  .ggppwwwwppgg.
  .ggwwwwwwwwgg.
  ..wwwwmmwwww..
  ..wwwwwwwwww..
  ..lwwlwwlwwl..
  ..ww..ww..ww..`),
  pixel("roles", "slime", "史莱姆", { b: "#4fa8e8", l: "#a8dcff", d: "#2f7cc0" }, `
  ..............
  ..............
  ..............
  .....bbbb.....
  ....bbbbbb....
  ...bllbbbbb...
  ..bllbbbbbbb..
  ..blbkbbkbbb..
  ..bbbkbbkbbb..
  .bbbbbbbbbbbb.
  .bbbbbmmbbbbb.
  .bbbbbbbbbbbb.
  .dbbbbbbbbbbd.
  ..dddddddddd..`),
  pixel("roles", "alien", "外星人", { a: "#8fce62", d: "#5d9a3c", y: "#ffd84f", b: "#1f2430", s: "#7a5fc0" }, `
  ..y........y..
  ...d......d...
  ....daaaad....
  ..aaaaaaaaaa..
  .aaaaaaaaaaaa.
  .aaaaaaaaaaaa.
  .abbbaaaabbba.
  .abwbbaabbwba.
  ..abbbaabbba..
  ...aaaaaaaa...
  ....aammaa....
  .....aaaa.....
  ......dd......
  ...ssssssss...`),
  pixel("roles", "skeleton", "骷髅", { b: "#2b2e33", r: "#e2574c", w: "#efeee2", d: "#c7c6b4", g: "#7c4fc4" }, `
  ..............
  ..............
  ....gggggg....
  ..ggwwwwwwgg..
  ..gwwwwwwwwg..
  ..gwwwwwwwwg..
  .ggbbbwwbbbgg.
  .ggbrbwwbrbgg.
  .ggbbbwwbbbgg.
  .ggwwwbbwwwgg.
  ...wbwbbwbw...
  ....wbwwbw....
  .....dddd.....
  ..bbwdwwdwbb..`),
  pixel("roles", "vampire", "吸血鬼", { b: "#23262f", s: "#e6dfe6", r: "#c8303a", g: "#8b2635" }, `
  ..............
  ..............
  ....gggggg....
  ..ggbbbbbbgg..
  ..gbbbbbbbbg..
  ..gbssbbssbg..
  .ggssssssssgg.
  .ggssrssrssgg.
  .ggssrssrssgg.
  .ggssssssssgg.
  .b.sswmmwss.b.
  .bbssssssssbb.
  .brrbwwwwbrrb.
  .bbbbwrrwbbbb.`),
  pixel("roles", "wizard", "巫师", { v: "#5a49b0", d: "#43358c", y: "#ffd84f", s: SKIN[0], g: GEAR[2] }, `
  ........vv....
  ......vvvv....
  .....vvyvv....
  ....vvvvvvv...
  ...vyvvvvvvv..
  .dddddddddddd.
  .ggssssssssgg.
  .ggssksskssgg.
  .ggssksskssgg.
  .ggwwwsswwwgg.
  ...wwwmmwww...
  ...wwwwwwww...
  ....wwwwww....
  ..vvvwwwwvvv..`),
  pixel("roles", "knight", "骑士", { a: "#b7c0ca", d: "#7e8a97", r: "#d2473a", b: "#23262f", e: "#ffe28a" }, `
  .....rrrr.....
  ......rrrr....
  ....aaaaaa....
  ...aaaaaaaa...
  ..awaaaaaaaa..
  ..awaaaaaaaa..
  .dddddddddddd.
  .dbbbebbebbbd.
  .dbbbebbebbbd.
  .dddddddddddd.
  ..aaadaadaaa..
  ..aaadaadaaa..
  ....dddddd....
  ..aaaaddaaaa..`, { gape: "#23262f" }),
  pixel("roles", "ninja", "忍者", { n: "#333a4d", d: "#252a38", r: "#d2473a", s: SKIN[1] }, `
  ..............
  ..............
  ....nnnnnn....
  ...nnnnnnnn...
  ..nnnnnnnnnn..
  ..rrrrrrrrrrrr
  ..nssssssssn.r
  ..nssksskssnr.
  ..nssksskssn..
  ..nssssssssn..
  ..nnnnnnnnnn..
  ...nnnnnnnn...
  ....dddddd....
  ..nnnnrrnnnn..`, { gape: "#171a24" }),
  pixel("roles", "pirate", "海盗", { r: "#c23b34", s: SKIN[1], h: HAIR[0], b: "#23262f", y: "#ffd84f", g: GEAR[0] }, `
  ..............
  ....rrrrrr....
  ...rrwrrwrr...
  ..rrrrrrrrrr..
  ..rwrrwrrwrrr.
  ..rrrrrrrrrrrr
  .ggsssbbbbbrr.
  .ggssksbbbsgg.
  .ggssksbbbsgg.
  .yyssssssssgg.
  ...hhhmmhhh...
  ...shhhhhhs...
  ....ssssss....
  ..bbwwwwwwbb..`),
  pixel("roles", "astronaut", "宇航员", { w: "#eef1f4", d: "#b4bdc8", v: "#2f4a74", s: SKIN[0], r: "#e2574c", b: "#4c7ce0" }, `
  ..............
  ....wwwwww....
  ...wwwwwwww...
  ..wwwwwwwwww..
  ..wvvvvvvvvw..
  .wwvssssssvww.
  .dwssssssssww.
  .dwssksskssww.
  .dwssksskssww.
  .wwssssssssww.
  .wwvssmmssvww.
  ..wwwwwwwwww..
  ...dddddddd...
  ..wwrwwwwbww..`),
  pixel("roles", "king", "国王", { y: "#f2bf34", d: "#c48a1c", r: "#d2473a", b: "#4c7ce0", s: SKIN[0], h: "#a9adb6", g: GEAR[4] }, `
  ..y...yy...y..
  ..yy.yyyy.yy..
  ..yyyyyyyyyy..
  ..yryybbyyry..
  ..dddddddddd..
  ..gssssssssg..
  .ggssssssssgg.
  .ggssksskssgg.
  .ggssksskssgg.
  .gghhhsshhhgg.
  ...hhhmmhhh...
  ...hhhhhhhh...
  ....hhhhhh....
  ..rrrhhhhrrr..`),
  pixel("roles", "devil", "小恶魔", { r: "#d9483f", d: "#a52d2d", y: "#ffd84f", h: "#f6e6c4", g: "#3a2a44" }, `
  ..h........h..
  ..hh......hh..
  ..hhgggggghh..
  ..grrrrrrrrg..
  ..grrrrrrrrg..
  ..grddrrddrg..
  .ggrrrrrrrrgg.
  .ggrryrryrrgg.
  .ggrryrryrrgg.
  .ggrrrrrrrrgg.
  ...rrwmmwrr...
  ...rrrrrrrr...
  ....dddddd....
  ..rrrrrrrrrr..`),
  pixel("roles", "zombie", "僵尸", { z: "#8fb27a", d: "#5f8152", h: "#3f3a35", r: "#a8472f", y: "#f3e27a", g: "#5b6474" }, `
  ..............
  ...h..h..h....
  ....gggggg....
  ..gghhhhhhgg..
  ..ghhzhhzhzg..
  ..gzzzzzzzzg..
  .ggzzzzzyyygg.
  .ggzzkzzykygg.
  .ggzzkzzyyygg.
  .ggdzzzzzzzgg.
  ...ddzmmzzz...
  ...zzzzzzdz...
  ....zzzzzz....
  ..rrdrrrrdrr..`),
  pixel("roles", "mushroom", "蘑菇", { r: "#d8443a", c: "#f3dfc0", d: "#d9bd95", p: "#eeb09a" }, `
  ....rrrrrr....
  ..rrwwrrrrrr..
  .rrrwwrrrwwrr.
  .rrrrrrrrwwrr.
  rrrrrrrrrrrrrr
  rwwrrrwwrrrrwr
  rwwrrrwwrrrrrr
  ...cckcckcc...
  ...cckcckcc...
  ...pccccccp...
  ...cccmmccc...
  ...cccccccc...
  ....dddddd....
  ....cccccc....`),
  pixel("roles", "pumpkin", "南瓜头", { o: "#ea8a2c", d: "#c4661a", y: "#ffe07a", s: "#5f7a34", g: "#4a3a5e" }, `
  ......ss......
  ......ss......
  ....oossoo....
  ..oodoooodoo..
  .oodooooooooo.
  .oodyooooydoo.
  .oodyyooyydoo.
  .ooyyyooyyyoo.
  .oodoooooodoo.
  .oodoyooyodoo.
  .oodyyyyyydoo.
  ..oodyooydoo..
  ....dddddd....
  ..gggggggggg..`, { gape: "#ffe07a" }),
  pixel("roles", "onigiri", "饭团", { b: "#2f3a34", p: "#f2a79c", d: "#d9d5c2", w: "#fbf9ee" }, `
  ......ww......
  .....wwww.....
  ....wwwwww....
  ....wwwwww....
  ...wwwwwwww...
  ...wwwwwwww...
  ..wwwkwwkwww..
  ..wwwkwwkwww..
  .wppwwwwwwppw.
  .wwwwwmmwwwww.
  .wwbbbbbbbbww.
  .wwbbbbbbbbww.
  .dwbbbbbbbbwd.
  ..dbbbbbbbbd..`, { mouth: [6, 9] }),
  pixel("roles", "dino", "恐龙装", { f: "#5aa86a", d: "#3f8250", y: "#f2bf34", s: SKIN[3], p: "#f2a79c" }, `
  ......yy......
  ....ffyyff....
  ...ffffffff...
  ..fwkffffkwf..
  ..ffffffffff..
  ..fwfwfwfwff..
  .yfssssssssfy.
  .ffssksskssff.
  .yfssksskssfy.
  .ffpsssssspff.
  ..fsssmmsssf..
  ..ffssssssff..
  ...ffffffff...
  ..ffffyyffff..`),
  pixel("roles", "shark", "鲨鱼装", { f: "#5b83ad", d: "#41658a", s: SKIN[0], p: "#f2a79c" }, `
  ......dd......
  .....ddd......
  ....ffffff....
  ...ffffffff...
  ..fkffffffkf..
  ..fwfwfwfwff..
  .ffssssssssff.
  .ffssksskssff.
  dffssksskssffd
  dffpsssssspffd
  ..fsssmmsssf..
  ..ffwwwwwwff..
  ...ffffffff...
  ..ffwwwwwwff..`),
  pixel("roles", "cloud", "小云朵", { w: "#f7fafc", l: "#c9dbe8", p: "#f4b4bd", y: "#ffd84f" }, `
  ..........yy..
  .....ww..yyyy.
  ...wwwwwwyyyy.
  ..wwwwwwwwyy..
  ..wwwwwwwwww..
  .wwwwwwwwwwww.
  .wwwwkwwkwwww.
  .wwwwkwwkwwww.
  .wppwwwwwwppw.
  .wwwwwmmwwwww.
  .lwwwwwwwwwwl.
  ..llllllllll..
  ...l...l...l..
  ..............`, { mouth: [6, 9] }),
];

export const FACES: Face[] = [...PEOPLE, ...ANIMALS, ...ROLES];
const BY_ID = new Map(FACES.map((f) => [f.id, f]));

/** 按昵称捏一个小人：同一个昵称，大家看到的都一样 */
function byName(name: string): Face {
  let h = 2166136261;
  for (const c of name.trim()) h = Math.imul(h ^ c.codePointAt(0)!, 16777619);
  // 每取一次就重新打散，免得颜色和发型总是成对出现
  const take = (n: number) => {
    h = (h + 0x6d2b79f5) | 0;
    let t = Math.imul(h ^ (h >>> 15), 1 | h);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) % n;
  };
  const gear = GEAR[take(GEAR.length)];
  const cut = take(CUT_COUNT);
  const hair = HAIR[take(HAIR.length)];
  return { id: "", name: "按昵称生成", group: "people", layers: person({ gear, cut, hair, skin: SKIN[take(SKIN.length)] }), mouth: [6, 10] };
}

/** 选过的头像；没选，或者是新版本才有的，就按昵称生成 */
export const faceOf = (name: string, id?: string): Face => (id && BY_ID.get(id)) || byName(name);
