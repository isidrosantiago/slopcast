// Runs the Worker on this computer, with a stand-in for GitHub, and sends it
// good and bad reports. Nothing leaves the computer.
import assert from "node:assert/strict";
import http from "node:http";
import { unstable_startWorker } from "wrangler";
import { clean, isEmail, KINDS } from "../src/check.js";

let filed = [];
let failIssues = false;
const github = http.createServer((q, s) => {
  let b = "";
  q.on("data", (d) => (b += d)).on("end", () => {
    const issue = q.url.endsWith("/issues");
    if (issue && failIssues) return s.writeHead(500).end("{}");
    filed.push({ method: q.method, url: q.url, auth: q.headers.authorization, body: JSON.parse(b) });
    s.writeHead(201, { "content-type": "application/json" }).end("{}");
  });
});
await new Promise((r) => github.listen(0, "127.0.0.1", r));

const start = (vars) =>
  unstable_startWorker({
    config: new URL("../wrangler.jsonc", import.meta.url).pathname.replace(/^\/([A-Z]:)/, "$1"),
    bindings: {
      GITHUB_API: { type: "plain_text", value: `http://127.0.0.1:${github.address().port}` },
      GITHUB_TOKEN: { type: "secret_text", value: "test-token" },
      ...Object.fromEntries(Object.entries(vars).map(([k, value]) => [k, { type: typeof value === "number" ? "json" : "plain_text", value }])),
    },
    dev: { persist: false, logLevel: "error", server: { port: 0 }, inspector: false, watch: false },
  });

let n = 0;
const make = (over = {}) => {
  const code = "SC-" + String(1000 + n++);
  return { code, kind: KINDS[0], text: `It broke ${n}`, email: "", report: `Slopcast problem report ${code}\n\n== Versions ==\nStudio: 1.3.0\n\n== Log ==\nline ${n} é\n`, ...over };
};
const send = async (worker, body, from = "203.0.113.1", raw = false) => {
  const r = await worker.fetch("http://x/report", { method: "POST", headers: { "content-type": "application/json", "cf-connecting-ip": from }, body: raw ? body : JSON.stringify(body) });
  return [r.status, await r.json()];
};

// The rules themselves.
assert.equal(clean("  a   b \r\n\r\n\r\n\r\nsee HTTPS://x.io/1 and www.y.z\u202e\u200b "), "a b\n\nsee [link removed] and [link removed]");
assert.equal(clean("é".repeat(5000)).length, 2000);
for (const e of ["ann@example.com", "a.b+c@mail.example.co.uk"]) assert.ok(isEmail(e), e);
for (const e of ["ann", "ann#1234", "@a.com", "a@b", "a@b@c.com", "a b@c.com", "a..b@c.com", "a@-c.com", "a@c.com`"]) assert.ok(!isEmail(e), e);

let w = await start({});
try {
  // A good one: a file with the whole text, and an issue nothing in it can break out of.
  const good = make({ text: "```\n@someone ![x](https://evil.example/a.png) <img src=x>", email: "ann@example.com" });
  assert.deepEqual(await send(w, good), [200, { ok: true, code: good.code }]);
  assert.equal(filed.length, 2);
  assert.match(filed[0].url, new RegExp(`/repos/isidrosantiago/slopcast-reports/contents/reports/\\d{4}-\\d\\d-\\d\\d-${good.code}-[0-9a-f]{8}\\.txt$`));
  assert.equal(Buffer.from(filed[0].body.content, "base64").toString(), good.report);
  assert.equal(filed[1].auth, "Bearer test-token");
  assert.equal(filed[1].body.title, `${good.code}: ${KINDS[0]}`);
  assert.ok(filed[1].body.body.startsWith("````text\n```\n@someone [link removed] <img src=x>\n````\n"), filed[1].body.body);

  // Sent again: answered, not filed twice, not counted.
  assert.deepEqual(await send(w, good), [200, { ok: true, code: good.code }]);
  assert.equal(filed.length, 2);

  // Not reports.
  for (const bad of [make({ kind: "Buy now" }), make({ email: "ann#1" }), make({ code: "SC-../x" }), make({ report: "hello" }), make({ text: 5 }), [], null, "x"]) {
    assert.deepEqual(await send(w, bad), [400, { error: "invalid" }], JSON.stringify(bad));
  }
  assert.equal((await send(w, "{", undefined, true))[0], 400);
  const big = make();
  big.report += "x".repeat(600 * 1024);
  assert.deepEqual(await send(w, big), [413, { error: "too-big" }]);
  assert.equal((await w.fetch("http://x/report")).status, 405);
  assert.equal((await w.fetch("http://x/")).status, 404);
  assert.equal(filed.length, 2, "none of them filed");

  // GitHub down: said so, and the try is not counted.
  failIssues = true;
  const later = make();
  assert.deepEqual(await send(w, later), [502, { error: "not-filed" }]);
  failIssues = false;
  assert.equal((await send(w, later))[0], 200);

  // Three an hour for one sender; another one still gets through.
  assert.equal((await send(w, make()))[0], 200);
  assert.deepEqual(await send(w, make()), [429, { error: "person" }]);
  assert.equal((await send(w, make(), "203.0.113.2"))[0], 200);

  // An IPv6 home is one sender, however its address ends.
  for (const end of ["1", "2:3", "abcd"]) assert.equal((await send(w, make(), `2001:db8:1:2::${end}`))[0], 200);
  assert.equal((await send(w, make(), "2001:db8:1:2:9:9:9:9"))[0], 429);
  assert.equal((await send(w, make(), "2001:db8:1:3::1"))[0], 200);

  // Many at once can't slip past the count.
  const many = await Promise.all(Array.from({ length: 12 }, () => send(w, make(), "198.51.100.7")));
  assert.equal(many.filter(([s]) => s === 200).length, 3);
} finally {
  await w.dispose();
}

// The day's total, and the off switch.
w = await start({ ALL_PER_DAY: 2 });
try {
  const all = [];
  for (let i = 0; i < 3; i++) all.push(await send(w, make(), `198.51.100.${i + 20}`));
  assert.deepEqual(all.map(([s]) => s), [200, 200, 429]);
  assert.deepEqual(all[2][1], { error: "all" });
} finally {
  await w.dispose();
}
w = await start({ REPORTS: "off" });
try {
  assert.deepEqual(await send(w, make()), [503, { error: "off" }]);
} finally {
  await w.dispose();
}
github.close();
console.log("all good");
process.exit(0);
