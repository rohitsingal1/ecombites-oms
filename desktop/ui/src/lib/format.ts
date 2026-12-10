/** yyyy-mm-dd (or an RFC 3339 timestamp) -> dd-mm-yyyy */
export function isoToDmy(iso: string): string {
  const [y, m, d] = iso.slice(0, 10).split("-");
  return `${d}-${m}-${y}`;
}

/** RFC 3339 timestamp -> "05-12-2026 14:32" in local time. */
export function when(ts: string): string {
  const t = new Date(ts);
  if (Number.isNaN(t.getTime())) return ts;
  const p = (n: number) => String(n).padStart(2, "0");
  return `${p(t.getDate())}-${p(t.getMonth() + 1)}-${t.getFullYear()} ${p(t.getHours())}:${p(t.getMinutes())}`;
}

/** Integer paise -> "1,00,000.00" (Indian grouping, no floats). Display only; Rust is the authority. */
export function inr(paise: number): string {
  const neg = paise < 0;
  const abs = BigInt(Math.abs(paise));
  const digits = (abs / 100n).toString();
  const frac = (abs % 100n).toString().padStart(2, "0");
  const n = digits.length;
  let out = "";
  for (let i = 0; i < n; i++) {
    const remaining = n - i;
    if (i > 0 && (remaining === 3 || (remaining > 3 && (remaining - 3) % 2 === 0))) out += ",";
    out += digits[i];
  }
  return `${neg ? "-" : ""}${out}.${frac}`;
}

/** Integer paise -> "₹1,00,000.00" */
export const rupees = (paise: number): string => (paise < 0 ? `-₹${inr(-paise)}` : `₹${inr(paise)}`);

/** Paise -> the text a seller would type back ("1049.5" style without grouping), or "" for none. */
export function paiseInput(p: number | null): string {
  if (p === null) return "";
  const r = Math.trunc(p / 100);
  const f = Math.abs(p % 100);
  return f === 0 ? String(r) : `${r}.${String(f).padStart(2, "0")}`;
}

/** Millimetres -> centimetres text, e.g. 305 -> "30.5". Integer maths only. */
export function mmToCm(mm: number | null): string {
  if (mm === null) return "";
  return mm % 10 === 0 ? String(mm / 10) : `${Math.trunc(mm / 10)}.${mm % 10}`;
}

/** Basis points -> "12.5" (no % sign). */
export function pct(bp: number): string {
  const w = Math.trunc(bp / 100);
  const f = bp % 100;
  if (f === 0) return String(w);
  return f % 10 === 0 ? `${w}.${f / 10}` : `${w}.${String(f).padStart(2, "0")}`;
}
