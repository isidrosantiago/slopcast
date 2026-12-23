// Takes a problem report from Slopcast Studio (POST /report, JSON) and files
// it in a private GitHub repository: the whole text as a file, and an issue
// that says what it is about.
//
// Studio checks and cleans a report before it sends it, but anybody can send
// here without Studio: everything is checked again, and what a sender wrote
// only ever stands inside a code block, where GitHub makes no links, images
// or mentions of it.
import { DurableObject } from "cloudflare:workers";
import { check } from "./check.js";

const MAX_BYTES = 512 * 1024;
const HOUR = 3600_000;
const DAY = 24 * HOUR;

const reply = (status, body) => Response.json(body, { status, headers: { "cache-control": "no-store" } });

export default {
  async fetch(request, env) {
    if (new URL(request.url).pathname !== "/report") return reply(404, { error: "not-found" });
    if (request.method !== "POST") return reply(405, { error: "method" });
    if (env.REPORTS !== "on") return reply(503, { error: "off" });
    if (!(request.headers.get("content-type") || "").startsWith("application/json")) return reply(415, { error: "invalid" });

    const text = await readUpTo(request, MAX_BYTES);
    if (text === null) return reply(413, { error: "too-big" });
    let report;
    try {
      report = check(JSON.parse(text));
    } catch {
      report = null;
    }
    if (!report) return reply(400, { error: "invalid" });

    const id = await sha256(JSON.stringify([report.kind, report.text, report.email, report.report]));
    const gate = env.GATE.get(env.GATE.idFromName("all"));
    const answer = await gate.take(sender(request), id, { hour: +env.PER_HOUR, day: +env.PER_DAY, all: +env.ALL_PER_DAY });
    // Sent before, as when the answer to it got lost: it is there already.
    if (answer === "same") return reply(200, { ok: true, code: report.code });
    if (answer !== "ok") return reply(429, { error: answer });

    try {
      await file(report, id, env);
    } catch (e) {
      // Not counted: it can be sent again.
      await gate.giveBack(id);
      console.error(String(e));
      return reply(502, { error: "not-filed" });
    }
    return reply(200, { ok: true, code: report.code });
  },
};

/** The body as text, or null once it is over `max` bytes. */
async function readUpTo(request, max) {
  if (+(request.headers.get("content-length") || 0) > max) return null;
  if (!request.body) return "";
  const parts = [];
  let size = 0;
  for await (const part of request.body) {
    size += part.byteLength;
    if (size > max) return null;
    parts.push(part);
  }
  return new Blob(parts).text();
}

/** Who sent it: an IPv4 address, or an IPv6 home's network (its first half). */
function sender(request) {
  const ip = request.headers.get("cf-connecting-ip") || "unknown";
  if (!ip.includes(":")) return ip;
  const [head, tail] = ip.split("::");
  const parts = head.split(":").filter(Boolean);
  if (tail !== undefined) while (parts.length < 8 - tail.split(":").filter(Boolean).length) parts.push("0");
  return parts.slice(0, 4).join(":");
}

async function sha256(text) {
  const bytes = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text)));
  return [...bytes].map((b) => b.toString(16).padStart(2, "0")).join("");
}

function base64(text) {
  const bytes = new TextEncoder().encode(text);
  if (bytes.toBase64) return bytes.toBase64();
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

/** `text` in a code block no run of backticks in it can close. */
export function block(text) {
  const longest = Math.max(2, ...(text.match(/`+/g) || []).map((r) => r.length));
  const fence = "`".repeat(longest + 1);
  return `${fence}text\n${text}\n${fence}`;
}

async function file(report, id, env) {
  const github = async (method, path, body) => {
    const r = await fetch(`${env.GITHUB_API || "https://api.github.com"}/repos/${env.REPO}/${path}`, {
      method,
      headers: {
        authorization: `Bearer ${env.GITHUB_TOKEN}`,
        accept: "application/vnd.github+json",
        "x-github-api-version": "2022-11-28",
        "user-agent": "slopcast-reports",
      },
      body: JSON.stringify(body),
    });
    if (!r.ok) throw new Error(`GitHub ${method} ${path.split("/")[0]}: ${r.status}`);
    return r.json();
  };
  const day = new Date().toISOString().slice(0, 10);
  const name = `reports/${day}-${report.code}-${id.slice(0, 8)}.txt`;
  // Tried again after only the issue failed, the file is there already.
  await github("PUT", `contents/${name}`, { message: `report ${report.code}`, content: base64(report.report) }).catch((e) => {
    if (!String(e).endsWith(": 422")) throw e;
  });
  const body = [
    block(report.text || "(no description)"),
    `Email: ${report.email ? "`" + report.email + "`" : "none given"}`,
    `[The whole report, with the log](https://github.com/${env.REPO}/blob/HEAD/${name})`,
  ].join("\n\n");
  await github("POST", "issues", { title: `${report.code}: ${report.kind}`, body });
}

/**
 * Counts the reports of the last day. There is one of these, so its counts
 * are exact. It keeps no addresses: only their hash, with a random salt of
 * its own, for a day.
 */
export class Gate extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    this.sql = ctx.storage.sql;
    this.sql.exec("CREATE TABLE IF NOT EXISTS sent (id TEXT PRIMARY KEY, who TEXT NOT NULL, at INTEGER NOT NULL)");
  }

  async take(address, id, limits) {
    let salt = await this.ctx.storage.get("salt");
    if (!salt) await this.ctx.storage.put("salt", (salt = crypto.randomUUID()));
    const who = await sha256(`${salt} ${address}`);
    // From here on nothing waits, so two reports can't take the same place.
    const now = Date.now();
    this.forget(now);
    const count = (where, ...values) => this.sql.exec(`SELECT COUNT(*) AS n FROM sent WHERE ${where}`, ...values).one().n;
    if (count("id = ?", id)) return "same";
    if (count("who = ? AND at > ?", who, now - HOUR) >= limits.hour || count("who = ?", who) >= limits.day) return "person";
    if (count("1") >= limits.all) return "all";
    this.sql.exec("INSERT INTO sent VALUES (?, ?, ?)", id, who, now);
    await this.ctx.storage.setAlarm(now + DAY + 1000);
    return "ok";
  }

  giveBack(id) {
    this.sql.exec("DELETE FROM sent WHERE id = ?", id);
  }

  forget(now) {
    this.sql.exec("DELETE FROM sent WHERE at <= ?", now - DAY);
  }

  alarm() {
    this.forget(Date.now());
  }
}
