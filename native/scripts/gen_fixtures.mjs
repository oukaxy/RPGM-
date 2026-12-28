import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';

globalThis.__RPGTL_TEST__ = true;
const app = await import('../../app.js');

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const outDir = path.resolve(__dirname, '../crates/rpgtl-core/tests/fixtures');
fs.mkdirSync(outDir, { recursive: true });

const writeJson = (name, obj) => {
  const p = path.join(outDir, `${name}.json`);
  fs.writeFileSync(p, JSON.stringify(obj, null, 2) + '\n', 'utf8');
  console.log(`wrote ${name}.json (${fs.statSync(p).size} bytes)`);
};

const b64 = (u8) => Buffer.from(u8).toString('base64');

// ---- 1. text_vocab.json ----
const langSamples = [
  'こんにちは、勇者よ！',
  'Hello world, welcome to the village!',
  'Halo semua, selamat datang di desa kami.',
  'Potion',
  '12345 !!!',
  'これはTestです',
  'Saya menyerang goblin dengan pedang api.',
  'The quick brown fox jumps over the lazy dog.',
  'Dan aku akan pergi ke sana hari ini.',
  'Dan said hello to Hari.',
  'Aku membeli ramuan pemulih di toko.',
];

const maskSamples = [
  '\\C[2]Hello \\N[1]!\\C[0]',
  '\\V[\\V[1]] gold %1$s %d &amp; {choice}',
  '\\AA[F]Testing \\FH[ON]mode\\FH[OFF]',
  '\\C[1]\\V[2]',
  'Plain text with no codes',
  'if(s[12]) en(s[3]) $gameVariables.value(1) \\nw[#{Chara.X}]#{Scenario.Msg1}',
  '\\I[5]ポーション\\C[0]',
  '\\{Loud!\\}',
];

const kwSamples = [
  ['if(s[12]) return true', 'if(s[12]) return true'],
  ['if(s[12]) return true', 'jika(s[12]) return true'],
  ['if (a == 1 && b == 2) return false', 'if (a == 1 && b == 2) return salah'],
  ['Aku pergi jika kamu setuju.', 'Aku pergi kalau kamu setuju.'],
  ['x = 1; while(x < 3) return nil', 'x = 1; while(x < 3) return nil'],
];

const codeProblemSamples = [
  ['Hello ⟦0⟧', 'Halo ⟦0⟧'],
  ['Hello ⟦0⟧', 'Halo \\C[2]⟦0⟧'],
  ['<名前>こんにちは', '<Nama>Halo'],
  ['if(s[1]) x = 2', 'jika(s[1]) x = 2'],
  ['Test ⟦0⟧', 'Tes <br> ⟦0⟧'],
];

const wrapSamples = [
  { text: 'Ini adalah kalimat dialog yang cukup panjang untuk menguji pemecahan baris otomatis di kotak pesan RPG Maker.', width: 30 },
  { text: 'Baris pendek\nDua baris', width: 40 },
  { text: 'KataSangatPanjangSekaliMelebihiBatas dan kata biasa lainnya', width: 15 },
];

const pageSamples = [
  { lines: ['Satu.', 'Dua.', 'Tiga.', 'Empat.', 'Lima.', 'Enam.'], rows: 4 },
  { lines: ['Satu', 'Dua', 'Tiga!', 'Empat', 'Lima', 'Enam', 'Tujuh', 'Delapan', 'Sembilan'], rows: 4 },
  { lines: ['A', 'B'], rows: 4 },
];

const cutRiskSamples = [
  { entry: { kind: 'field', category: 'items-label', path: '["1","name"]', original: '薬草', translation: 'Ramuan Penyembuh Ajaib Sangat Panjang', status: 'done', meta: {} }, cfg: { wrapWidth: 48, wrapFace: 38, wrapRows: 4 } },
  { entry: { kind: 'field', category: 'items-label', path: '["1","name"]', original: '薬草', translation: 'Herbal', status: 'done', meta: {} }, cfg: { wrapWidth: 48, wrapFace: 38, wrapRows: 4 } },
  { entry: { kind: 'block', category: 'dialog', path: '["events",1,"pages",0,"list",0]', original: 'こんにちは', translation: 'KalimatSangatPanjangTanpaSpasiYangMelebihiLebarKotakDialogSekalipunDipecah', status: 'done', meta: { face: true } }, cfg: { wrapWidth: 48, wrapFace: 38, wrapRows: 4 } },
  { entry: { kind: 'field', category: 'items-deskripsi', path: '["1","description"]', original: '回復', translation: 'Memulihkan sejumlah besar HP untuk seluruh anggota party dalam pertarungan yang sangat panjang dan melelahkan sekali.', status: 'done', meta: {} }, cfg: { wrapWidth: 30, wrapFace: 24, wrapRows: 4 } },
];

const labelLimitSamples = [
  { entry: { kind: 'field', category: 'items-label', original: '薬草' }, cfg: { labelMax: true } },
  { entry: { kind: 'field', category: 'choice', original: 'はい' }, cfg: { labelMax: true } },
  { entry: { kind: 'field', category: 'actorname', original: 'アレックス・フォン・シュタイン' }, cfg: { labelMax: true } },
  { entry: { kind: 'block', category: 'dialog', original: 'こんにちは' }, cfg: { labelMax: true } },
  { entry: { kind: 'field', category: 'items-label', original: '薬草' }, cfg: { labelMax: false } },
];

const fixKanaSamples = [
  'Ah... あっ、んっ',
  'ちょっと待って -> ちょっと',
  'ああーっ！',
  '漢字とかなの文章です',
  'あいうえおかきくけこさしすせそ',
  'キターッ！',
];

const foreignSamples = [
  ['Halo, obrigado muito!', 'こんにちは'],
  ['Mais-kun pergi ke pasar', 'Mais-kun went to the market'],
  ['Dia berkata café itu enak', 'He said the cafe was good'],
  ['Dia berkata café itu enak', 'He said the café was good'],
  ['Selamat pagi semuanya!', 'Good morning everyone!'],
  ['Gracias amigo pero no', 'Thank you friend but no'],
];

const englishSamples = [
  ['Aku sedang walking in the forest bersama Alice', 'I am walking in the forest with Alice'],
  ['Selamat datang di Guild dan selamat menjalankan Quest', 'Welcome to the Guild'],
  ['Aku pergi ke sana sekarang', 'I am going there now'],
  ['Ini adalah _OS atau HELLO error', 'This is an error'],
  ['Dia suka Red dan Blue', 'She likes red and blue'],
];

const numSamples = [
  ['Level 8', 'Level 9'],
  ['10万ゴールド', '100.000 emas'],
  ['2割の確率', '20% peluang'],
  ['五割の確率', '50% peluang'],
  ['Four apples', '4 apel'],
  ['Level 12', 'Level dua belas'],
  ['\\V[1] mendapat 500 emas', '\\V[1] mendapat 500 emas'],
];

const lenSamples = [
  ['This is a sufficiently long English sentence used to test length ratios.', 'Pendek.'],
  ['This is a sufficiently long English sentence used to test length ratios.', 'Ini adalah kalimat bahasa Indonesia yang cukup panjang untuk menguji rasio panjang terjemahan.'],
  ['短い', 'Ini terjemahan yang panjang sekali dari bahasa Jepang'],
  ['This is a sufficiently long English sentence used to test length ratios.', 'a '.repeat(200)],
];

const keyOnlySamples = [
  '\\nw[#{Chara.X}]#{Scenario.Msg1}',
  '#{Scenario.Msg1} Halo dunia',
  '${UI.OK}',
  '{{name}}',
  'Normal dialog text',
];

const straySamples = [
  'Halo semua・teman',
  'Haloー',
  'Halo こんにちは',
  'Halo Привет',
  'Halo 안녕',
  'Halo مرحبا',
  'Halo 世界',
];

const simSamples = [
  ['Aku mendapat 5 apel merah.', 'Aku mendapat 10 apel merah.'],
  ['Hello world', 'Hello world'],
  ['Selamat pagi', 'Selamat malam'],
];

writeJson('text_vocab', {
  langInfo: langSamples.map((s) => ({ input: s, expected: app.langInfo(s) })),
  langAllowedEn: langSamples.map((s) => ({ input: s, expected: app.langAllowed(s, 'en') })),
  maskUnmask: maskSamples.map((s) => {
    const m = app.maskText(s);
    const u = app.unmaskText(m.text, m.tokens);
    return { input: s, masked: m.text, tokens: [...m.tokens], lead: m.tokens.lead, trail: m.tokens.trail, unmasked: u };
  }),
  kwLost: kwSamples.map(([o, t]) => ({ orig: o, tr: t, expected: app.kwLost(o, t) })),
  codeProblem: codeProblemSamples.map(([o, t]) => ({ orig: o, tr: t, expected: app.codeProblem(o, t) })),
  visWidth: ['Hello', 'こんにちは', '\\C[2]Hi\\N[1]\\I[3]!', 'a\\V[1]b'].map((s) => ({ input: s, expected: app.visWidth(s) })),
  wrapLines: wrapSamples.map((c) => ({ ...c, expected: app.wrapLines(c.text, c.width) })),
  splitPages: pageSamples.map((c) => ({ ...c, expected: app.splitPages(c.lines, c.rows) })),
  cutRisk: cutRiskSamples.map((c) => ({ ...c, expected: app.cutRisk(c.entry, c.cfg) })),
  labelLimit: labelLimitSamples.map((c) => ({ ...c, expected: app.labelLimit(c.entry, c.cfg) })),
  isTranslatable: [
    ['こんにちは', 'ja'], ['Hello', 'ja'], ['Hello', 'en'], ['\\C[2]', 'all'], ['Halo', 'auto'], ['こんにちは', 'auto'], ['Bonjour', 'all'],
  ].map(([s, src]) => ({ input: s, src, expected: app.isTranslatable(s, src) })),
  keyOnly: keyOnlySamples.map((s) => ({ input: s, expected: app.keyOnly(s) })),
  fixKana: fixKanaSamples.map((s) => ({ input: s, expected: app.fixKana(s) })),
  foreignWords: foreignSamples.map(([t, o]) => ({ tr: t, orig: o, expected: app.foreignWords(t, o) })),
  englishWords: englishSamples.map(([t]) => ({ tr: t, expected: app.englishWords(t) })),
  englishLeft: englishSamples.map(([t, o]) => ({ tr: t, orig: o, expected: app.englishLeft(t, 'id', o) })),
  garbled: englishSamples.map(([t, o]) => ({ tr: t, orig: o, expected: app.garbled(t, o) })),
  stray: straySamples.map((s) => ({ input: s, expected: app.stray(s) })),
  numDiff: numSamples.map(([o, t]) => ({ orig: o, tr: t, expected: app.numDiff(o, t) })),
  lenOff: lenSamples.map(([o, t]) => ({ orig: o, tr: t, expected: app.lenOff(t, o) })),
  leftUntranslated: [
    { original: 'こんにちは、勇者よ！', translation: 'こんにちは、勇者よ！', tgt: 'id' },
    { original: 'Hello my friend, welcome here.', translation: 'Hello my friend, welcome here.', tgt: 'id' },
    { original: 'Potion', translation: 'Potion', tgt: 'id' },
    { original: 'Halo semuanya', translation: 'Halo semuanya', tgt: 'id' },
  ].map((e) => ({ entry: e, tgt: e.tgt, expected: app.leftUntranslated(e, e.tgt) })),
  similarity: simSamples.map(([a, b]) => ({ a, b, expected: app.similarity(a, b) })),
  glossary: {
    text: '# comment\nアリス = Alice\nポーション = Ramuan\n魔王: Raja Iblis',
    parsed: app.parseGlossary('# comment\nアリス = Alice\nポーション = Ramuan\n魔王: Raja Iblis'),
    termsFor: app.termsFor(app.parseGlossary('アリス = Alice\nポーション = Ramuan'), 'アリスはポーションを買った'),
    glossMissing: app.glossMissing(app.parseGlossary('アリス = Alice\nポーション = Ramuan'), 'アリスはポーションを買った', 'Alice membeli obat'),
    notesParsed: app.parseNotes('# note\nアリス: sopan, pakai saya/Anda\nバルト: kasar, pakai gue/lo'),
    simNorm: ['Level 12 HP 500', '  Get  3   potions!'].map((s) => ({ input: s, expected: app.simNorm(s) })),
  },
});

// ---- 2. marshal.json ----
const marshalViews = [
  { name: 'nil', view: null },
  { name: 'bool_true', view: true },
  { name: 'bool_false', view: false },
  { name: 'fixnum_boundaries', view: [0, 1, 122, 123, -1, -123, -124, 255, 256, -256, 65536, -65536, 1073741823, -1073741824] },
  { name: 'bignum', view: [{ __big: '1073741824' }, { __big: '-99999999999999999999' }] },
  { name: 'utf8_and_ascii_and_raw', view: ['こんにちは', { __a: 'ASCII_8BIT' }, { __s: b64(new Uint8Array([0x82, 0xa0, 0x82, 0xa2])), __iv: [['E', false]] }] },
  { name: 'symbol_links', view: [{ __y: 'hello' }, { __y: 'hello' }, { __y: '日本語' }] },
  { name: 'float_dup', view: [{ __f: '1.5' }, { __f: '1.5' }, { __f: '0' }, { __f: '3.14159' }] },
  { name: 'hashes', view: [
    { __h: 'i', 2: 'dua', 1: 'satu', __ord: ['2', '1'] },
    { __h: 's', b: 'B', a: 'A', __ord: ['b', 'a'] },
    { __hp: [[{ __y: 'k' }, 42]], __hd: null },
  ] },
  { name: 'event_command_obj', view: { __c: 'RPG::EventCommand', code: 401, indent: 0, parameters: ['こんにちは！'] } },
  { name: 'userdef_and_usermarshal_and_re', view: [
    { __u: 'Color', b64: b64(new Uint8Array(32).fill(7)) },
    { __U: 'CustomType', v: [1, 2, 3] },
    { __re: b64(Buffer.from('foo\\d+', 'utf8')), o: 1 },
    { __k: 'c', n: 'RPG::Map' },
  ] },
];

// Build an explicit raw Marshal 4.8 binary with an object link (0x40) pointing to obj 1 (a string).
const linkBytes = new Uint8Array([
  0x04, 0x08, // Marshal 4.8
  0x5b, 0x07, // Array len 2 (obj 0)
  0x49, 0x22, 0x09, 0x48, 0x61, 0x6c, 0x6f, 0x06, 0x3a, 0x06, 0x45, 0x54, // "Halo" UTF-8 (obj 1)
  0x40, 0x06, // @1 (link to obj 1)
]);

writeJson('marshal', {
  cases: marshalViews.map((c) => {
    const bin = app.viewToMarshal(c.view);
    const round = app.marshalToView(bin);
    return { name: c.name, view: c.view, bytesB64: b64(bin), round };
  }),
  objectLinkCase: {
    bytesB64: b64(linkBytes),
    expectedView: app.marshalToView(linkBytes),
  },
});

// ---- 3. rgss3a.json ----
function rgssXor(u8, k) {
  const out = new Uint8Array(u8.length);
  const a = new DataView(u8.buffer, u8.byteOffset, u8.length);
  const o = new DataView(out.buffer);
  let i = 0;
  for (; i + 4 <= u8.length; i += 4) {
    o.setUint32(i, (a.getUint32(i, true) ^ k) >>> 0, true);
    k = (Math.imul(k, 7) + 3) >>> 0;
  }
  for (let j = 0; i < u8.length; i++, j += 8) out[i] = u8[i] ^ ((k >>> j) & 255);
  return out;
}
function buildRgss3a(seed, files) {
  const head = new Uint8Array(12);
  head.set(Buffer.from('RGSSAD\0', 'ascii'), 0);
  head[7] = 3;
  new DataView(head.buffer).setUint32(8, seed >>> 0, true);
  const key = (Math.imul(seed, 9) + 3) >>> 0;
  const tblLen = files.reduce((s, f) => s + 16 + Buffer.byteLength(f.name, 'utf8'), 0) + 4;
  const tbl = new Uint8Array(tblLen);
  const dv = new DataView(tbl.buffer);
  let pos = 0, off = 12 + tblLen;
  const encParts = [];
  for (const f of files) {
    const nb = Buffer.from(f.name, 'utf8');
    dv.setUint32(pos, (off ^ key) >>> 0, true);
    dv.setUint32(pos + 4, (f.data.length ^ key) >>> 0, true);
    dv.setUint32(pos + 8, (f.fk ^ key) >>> 0, true);
    dv.setUint32(pos + 12, (nb.length ^ key) >>> 0, true);
    for (let i = 0; i < nb.length; i++) tbl[pos + 16 + i] = nb[i] ^ ((key >>> (8 * (i % 4))) & 255);
    pos += 16 + nb.length;
    off += f.data.length;
    encParts.push(rgssXor(f.data, f.fk));
  }
  dv.setUint32(pos, key >>> 0, true);
  return Buffer.concat([head, tbl, ...encParts]);
}

const sysRv = Buffer.from(app.viewToMarshal({ __c: 'RPG::System', game_title: 'テスト', currency_unit: 'G', terms: { __c: 'RPG::System::Terms', basic: ['Lv'], params: ['HP'], etypes: ['W'], commands: ['Fight'] }, skill_types: ['', '魔法'], weapon_types: [''], armor_types: [''], elements: [''] }));
const actRv = Buffer.from(app.viewToMarshal([null, { __c: 'RPG::Actor', name: 'アリス', nickname: '勇者', profile: '旅人', note: '' }]));
const pngDummy = Buffer.from('PNG_DUMMY_BYTES_0123456789');
const sysRvNew = Buffer.from(app.viewToMarshal({ __c: 'RPG::System', game_title: 'Tes Game', currency_unit: 'G', terms: { __c: 'RPG::System::Terms', basic: ['Lv'], params: ['HP'], etypes: ['W'], commands: ['Fight'] }, skill_types: ['', 'Sihir'], weapon_types: [''], armor_types: [''], elements: [''] }));

const origRgss = buildRgss3a(0x12345678, [
  { name: 'Data\\System.rvdata2', fk: 0x11223344, data: sysRv },
  { name: 'Graphics\\dummy.png', fk: 0x55667788, data: pngDummy },
  { name: 'Data\\Actors.rvdata2', fk: 0x99aabbcc, data: actRv },
]);
const rebuiltRgss = buildRgss3a(0x12345678, [
  { name: 'Data\\System.rvdata2', fk: 0x11223344, data: sysRvNew },
  { name: 'Graphics\\dummy.png', fk: 0x55667788, data: pngDummy },
  { name: 'Data\\Actors.rvdata2', fk: 0x99aabbcc, data: actRv },
]);

writeJson('rgss3a', {
  seed: 0x12345678,
  origB64: b64(origRgss),
  expectedSystemB64: b64(sysRv),
  expectedActorsB64: b64(actRv),
  replacementSystemB64: b64(sysRvNew),
  expectedRebuiltB64: b64(rebuiltRgss),
});

// ---- 4. extract_patch.json ----
const mvMap = {
  displayName: '始まりの村',
  events: [
    null,
    {
      pages: [
        {
          list: [
            { code: 101, indent: 0, parameters: ['Actor1', 0, 0, 2, 'アリス'] },
            { code: 401, indent: 0, parameters: ['こんにちは！\\C[2]勇者様\\C[0]！'] },
            { code: 401, indent: 0, parameters: ['今日はいい天気ですね。'] },
            { code: 102, indent: 0, parameters: [['はい', 'いいえ'], 1, 0, 2, 0] },
            { code: 402, indent: 0, parameters: [0, 'はい'] },
            { code: 404, indent: 0, parameters: [] },
            { code: 355, indent: 0, parameters: ['msg = "今日はいい天気だ"'] },
            { code: 108, indent: 0, parameters: ['\\>注意：ここからイベントが始まります'] },
            { code: 357, indent: 0, parameters: ['MyPlug', 'Show', 'Show', { text: 'プラグイン本文' }] },
            { code: 356, indent: 0, parameters: ['D_TEXT テスト表示 32'] },
            { code: 0, indent: 0, parameters: [] },
          ],
        },
      ],
    },
  ],
};

const mvActors = [
  null,
  { name: 'アリス', nickname: '聖女', profile: '村の少女。', note: '<図鑑特徴:優しい性格>' },
];

const mvSystem = {
  gameTitle: 'サンプルゲーム',
  currencyUnit: 'G',
  terms: { basic: ['レベル'], commands: ['戦う'], messages: { alwaysDash: '常時ダッシュ' } },
  skillTypes: ['', '魔法'],
  weaponTypes: [''],
  armorTypes: [''],
  equipTypes: [''],
  elements: ['', '炎'],
  variables: ['', '内部変数'],
  switches: ['', '内部スイッチ'],
};

const pluginsArr = [
  { name: 'YEP_MessageCore', status: true, description: 'desc', parameters: { 'Word Wrap': 'true' } },
  {
    name: 'Torigoya_Achievement2',
    status: true,
    description: 'desc',
    parameters: {
      'Item List': JSON.stringify([JSON.stringify({ key: 'first_win', title: '初勝利', description: '"最初の戦いに勝った"' })]),
      ItemDrawScript: 'this.drawTextEx("\\\\c[23]所持金\\\\c[0]", 0, 0);',
    },
  },
];
const pluginsJsText = 'var $plugins =\n' + JSON.stringify(pluginsArr) + ';\n';

const aceMap = {
  __c: 'RPG::Map',
  display_name: '最初の街',
  events: {
    __h: 'i',
    1: {
      __c: 'RPG::Event',
      pages: [
        {
          __c: 'RPG::Event::Page',
          list: [
            { __c: 'RPG::EventCommand', code: 101, indent: 0, parameters: ['Actor1', 0, 0, 2] },
            { __c: 'RPG::EventCommand', code: 401, indent: 0, parameters: ['ようこそ！'] },
            { __c: 'RPG::EventCommand', code: 0, indent: 0, parameters: [] },
          ],
        },
      ],
    },
  },
};

const allowText = 'mz MyPlug.Show.text\nmv D_TEXT\nparam auto';
const allow = app.parseAllow(allowText);
const mvMapExtracted = app.extractFile('data/Map001.json', mvMap, { src: 'ja', allow, strict: true, skipKeys: true });
const mvActorsExtracted = app.extractFile('data/Actors.json', mvActors, { src: 'ja', allow, strict: true, skipKeys: true });
const mvSystemExtracted = app.extractFile('data/System.json', mvSystem, { src: 'ja', allow, strict: true, skipKeys: true });
const pluginsExtracted = app.extractFile('js/plugins.js', app.parsePluginsJs(pluginsJsText).arr, { src: 'ja', allow, strict: true, skipKeys: true });
const aceMapExtracted = app.extractFile('Data/Map001.rvdata2', aceMap, { src: 'ja', allow, strict: true, skipKeys: true });

const covered = new Set();
for (const e of mvMapExtracted) {
  e.original.split('\n').forEach((l) => covered.add(l.trim()));
  if (e.meta?.speaker) covered.add(e.meta.speaker.trim());
}
const mapGaps = [...app.scanGaps('data/Map001.json', mvMap, covered)];

const trEntries = mvMapExtracted.map((e) => {
  const map = {
    '始まりの村': 'Desa Awal',
    'アリス': 'Alice',
    'こんにちは！\\C[2]勇者様\\C[0]！\n今日はいい天気ですね。': 'Halo! \\C[2]Pahlawan\\C[0]! Hari ini cuacanya cerah sekali untuk berpetualang.',
    'はい': 'Ya',
    'いいえ': 'Tidak',
    '今日はいい天気だ': 'Hari ini cerah',
    '\\>注意：ここからイベントが始まります': '\\>Perhatian: event dimulai dari sini',
    'プラグイン本文': 'Teks plugin',
    'テスト表示': 'Tampilan tes',
  };
  return { ...e, translation: map[e.original] || e.original, status: 'done' };
});

const patchRes = app.buildPatch(
  [{ path: 'data/Map001.json', text: JSON.stringify(mvMap) }],
  trEntries,
  { model: 'test-model', date: new Date('2026-12-28T00:00:00.000Z'), wrap: { width: 32, face: 28, rows: 2, measure: app.visWidth }, allow, src: 'ja' },
);

const tamperedMap = JSON.parse(JSON.stringify(mvMap));
tamperedMap.events[1].pages[0].list[5].code = 999;
const diffTampered = app.diffGuard(mvMap, tamperedMap, 'data/Map001.json', allow, 'ja');

const scriptsRv = app.viewToMarshal([
  [1, 'Main', { __s: b64(zlib.deflateSync(Buffer.from('# comment\n=begin\nignored = "こんにちは"\n=end\ntext = "こんにちは世界"\n', 'utf8'))) }],
]);
const scriptsDiag = await app.scanScripts(scriptsRv);

writeJson('extract_patch', {
  allowText,
  allow,
  msgPlugins: app.detectMessagePlugins(pluginsJsText),
  mvMap,
  mvActors,
  mvSystem,
  pluginsJsText,
  aceMap,
  extracted: {
    mvMap: mvMapExtracted,
    mvActors: mvActorsExtracted,
    mvSystem: mvSystemExtracted,
    plugins: pluginsExtracted,
    aceMap: aceMapExtracted,
  },
  mapGaps,
  patch: {
    entries: trEntries,
    ok: patchRes.ok,
    problems: patchRes.problems,
    warnings: patchRes.warnings,
    stat: patchRes.stat,
    patchedMap: JSON.parse(Buffer.from(patchRes.files[0].data).toString('utf8')),
  },
  diffGuardTampered: diffTampered,
  scriptsFixture: {
    bytesB64: b64(scriptsRv),
    expected: scriptsDiag,
  },
  normalizePaths: [
    'game/www/data/Map001.json',
    'data/System.json',
    'Data/Map002.rvdata2',
    'game/Data/CommonEvents.rvdata2',
    'audio/bgm/Theme.ogg',
    'data/sub/extra.json',
  ].map((p) => ({ input: p, expected: app.normalizeDataPath(p) })),
});

// ---- 5. backup.json ----
writeJson('backup', {
  version: app.BACKUP_VERSION,
  manifestShape: {
    app: 'rpgtl-backup',
    version: app.BACKUP_VERSION,
    project: {
      id: 'p123abc',
      engine: 'MZ',
      src: 'ja',
      tgt: 'id',
      files: 1,
      total: 1,
      counts: { map: 1 },
      msgPlugins: [],
      broken: [],
      gaps: [],
      langSkip: {},
      pluginsSeen: false,
      paramNote: '',
      catV: 2,
      keySkipped: 0,
      updatedAt: 1735344000000,
    },
    entries: 1,
    done: 1,
    settings: {
      glossary: 'アリス = Alice',
      style: app.DEFAULT_STYLE,
      charNotes: 'アリス: sopan',
      pluginAllow: 'param auto',
    },
    orig: [{ file: 'orig/0.txt', path: 'data/Map001.json' }],
  },
  entries: [
    {
      projectId: 'p123abc',
      file: 'data/Map001.json',
      path: '["displayName"]',
      kind: 'field',
      category: 'map',
      original: '始まりの村',
      translation: 'Desa Awal',
      status: 'done',
      order: 0,
      lineCount: 1,
      meta: {},
      source: 'ja',
      error: '',
      reviewed: false,
      hash: 'dummy',
    },
  ],
  orig0: JSON.stringify({ displayName: '始まりの村', events: [null] }),
});
