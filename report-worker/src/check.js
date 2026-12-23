// What a report must look like: the same rules as Studio's own
// (slopcast-studio/src/report.rs).

export const KINDS = [
  "My stations don't show in the game",
  "A station's picture is missing or wrong",
  "No sound, or the wrong sound",
  "The game crashes or won't start",
  "Something in Studio",
  "Something else",
];
const TEXT_MAX = 2000;

/** Control characters (line ends and tabs stay), and those nobody sees. */
const HIDDEN = /[\u0000-\u0008\u000b-\u001f\u007f-\u009f\u00ad\u061c\u180e\u200b-\u200f\u202a-\u202e\u2060-\u206f\ufeff\ufff9-\ufffb]|[\u{e0000}-\u{e007f}]/gu;
const visible = (s) => s.replace(HIDDEN, "");

const LINK = /:\/\/|www\.|data:|javascript:|mailto:|discord\.gg\/|t\.me\/|bit\.ly\//i;

export function clean(text) {
  const lines = visible(text)
    .split("\n")
    .map((l) => l.split(/\s+/).filter(Boolean).map((w) => (LINK.test(w) ? "[link removed]" : w)).join(" "));
  return [...lines.join("\n").replace(/\n{3,}/g, "\n\n").trim()].slice(0, TEXT_MAX).join("");
}

export function isEmail(s) {
  const [name, host, more] = s.split("@");
  return (
    more === undefined && !!host && s.length <= 254 && name.length <= 64 &&
    /^[a-z\d_%+-]+(\.[a-z\d_%+-]+)*$/i.test(name) &&
    /^([a-z\d]([a-z\d-]{0,61}[a-z\d])?\.)+[a-z]{2,63}$/i.test(host)
  );
}

/** The report, checked and cleaned, or null if it is not one of Studio's. */
export function check(said) {
  if (typeof said !== "object" || said === null) return null;
  const { code, kind, text, email, report } = said;
  if (![code, kind, text, email, report].every((v) => typeof v === "string")) return null;
  if (!/^SC-[A-Z\d]{4}$/.test(code) || !KINDS.includes(kind)) return null;
  if (email !== "" && !isEmail(email)) return null;
  const whole = visible(report);
  if (!whole.startsWith(`Slopcast problem report ${code}\n`) || !whole.includes("\n== Versions ==\n") || !whole.includes("\n== Log")) return null;
  return { code, kind, text: clean(text), email, report: whole };
}
