// Cloudflare Worker: proxy CORS multi-provider untuk RPG Translator.
// Pemakaian di app: Base URL = https://NAMA-WORKER.workers.dev/<alias>/<path provider>
// Contoh: https://nama.workers.dev/or/api/v1  -> OpenRouter
// API key tetap diisi di app (dikirim lewat header Authorization), tidak disimpan di Worker.

// Tambah/ubah provider di sini: alias -> alamat dasar provider (tanpa path di belakangnya kalau path ikut ditulis di Base URL).
const PROVIDERS = {
  or: "https://openrouter.ai",        // Base URL app: .../or/api/v1
  ds: "https://api.deepseek.com",     // Base URL app: .../ds/v1
  groq: "https://api.groq.com",       // Base URL app: .../groq/openai/v1
  tiar: "https://ai.tiarina.cloud",   // Base URL app: .../tiar/v1
  sinar: "https://ai.sinarcloud.com", // Base URL app: .../sinar/v1
};

// Origin yang boleh memakai proxy ini lewat browser.
// Bisa ditimpa dengan variabel ALLOWED_ORIGINS di Cloudflare (pisahkan dengan koma).
const DEFAULT_ORIGINS = ["https://translatorrpgm.vercel.app"];

export default {
  async fetch(req, env) {
    const allowed = (env.ALLOWED_ORIGINS ? env.ALLOWED_ORIGINS.split(",") : DEFAULT_ORIGINS).map((s) => s.trim());
    const origin = req.headers.get("origin") || "";
    const cors = {
      "access-control-allow-origin": allowed.includes(origin) ? origin : allowed[0],
      "access-control-allow-headers": "authorization,content-type",
      "access-control-allow-methods": "GET,POST,OPTIONS",
      "access-control-max-age": "86400",
      vary: "Origin",
    };
    const json = (status, obj) =>
      new Response(JSON.stringify(obj), { status, headers: { ...cors, "content-type": "application/json" } });

    if (req.method === "OPTIONS") return new Response(null, { status: 204, headers: cors });
    if (req.method !== "GET" && req.method !== "POST") return json(405, { error: { message: "Method not allowed" } });
    if (origin && !allowed.includes(origin)) return json(403, { error: { message: "Origin tidak diizinkan" } });

    const u = new URL(req.url);
    const [, alias, ...rest] = u.pathname.split("/");
    const base = PROVIDERS[alias];
    if (!base) return json(404, { error: { message: `Provider "${alias}" tidak dikenal. Pilihan: ${Object.keys(PROVIDERS).join(", ")}` } });

    const target = base + "/" + rest.join("/") + u.search;
    let res;
    try {
      res = await fetch(target, {
        method: req.method,
        headers: {
          authorization: req.headers.get("authorization") || "",
          "content-type": req.headers.get("content-type") || "application/json",
        },
        body: req.method === "GET" ? undefined : req.body,
      });
    } catch (e) {
      return json(502, { error: { message: "Gagal menghubungi provider: " + (e && e.message ? e.message : e) } });
    }

    const out = new Headers(res.headers);
    for (const [k, v] of Object.entries(cors)) out.set(k, v);
    out.delete("content-encoding");
    out.delete("content-length");
    return new Response(res.body, { status: res.status, statusText: res.statusText, headers: out });
  },
};
