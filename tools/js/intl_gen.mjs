// Generate crates/intl/src/intl_data.rs: date and time patterns and names from Node's ICU (CLDR data, Unicode license).
// Only Intl.DateTimeFormat of this Node runs here; no page code.
//   node tools/js/intl_gen.mjs > crates/intl/src/intl_data.rs
//
// A pattern is text with fields `{Xw}`: X is w (weekday), c (stand-alone weekday), y, M, L (stand-alone month), d, the hour
// (h 1-12, K 0-11, H 0-23, k 1-24); L and O, c and e are other sets of month and weekday names (see `names`), m, s, a (AM or PM), B (a day period by hour), z (zone name);
// w is 1 (no padding, a full year), 2 (two digits) or n, s, l (narrow, short, long). Literals never contain `{`.
import { LOCALES, ENGLISH } from "./intl_locales.mjs";

const REF = new Date(Date.UTC(2024, 0, 5, 3, 4, 7)); // Fri 2024-01-05 03:04:07: every number is one digit, so padding shows
const W = [undefined, "narrow", "short", "long"],
  Y = [undefined, "numeric", "2-digit"],
  MO = [undefined, "numeric", "2-digit", "narrow", "short", "long"],
  D = [undefined, "numeric", "2-digit"],
  N = [undefined, "numeric", "2-digit"];
const HC = ["h11", "h12", "h23", "h24"],
  STY = [undefined, "full", "long", "medium", "short"];
const fmt = (loc, o) => new Intl.DateTimeFormat(loc, { timeZone: "UTC", ...o });
const part = (f, d, type) =>
  f.formatToParts(d).find((p) => p.type === type)?.value;
const at = (m, day, h = 3) => new Date(Date.UTC(2024, m, day, h, 4, 7));

const pool = new Map(); // pattern -> index (0 is the empty pattern)
const intern = (p) => {
  if (p.includes("\0")) throw new Error(p);
  if (!pool.has(p)) pool.set(p, pool.size);
  return pool.get(p);
};
intern("");
// Glue of a date and a time: [before, between, after]. The English joiners are 0 and 1: a `timeZoneName` option adds the name
// with them.
const joiners = [["", ", ", ""], ["", " at ", ""]];
const joiner = (j) => {
  const k = JSON.stringify(j);
  if (!joiners.some((x) => JSON.stringify(x) === k)) joiners.push(j);
  return joiners.findIndex((x) => JSON.stringify(x) === k);
};

for (const loc of LOCALES) {
  const o = new Intl.DateTimeFormat(loc).resolvedOptions();
  if (
    o.calendar !== "gregory" ||
    o.numberingSystem !== "latn" ||
    o.locale !== loc
  )
    throw new Error(`${loc}: ${o.locale} ${o.calendar} ${o.numberingSystem}`);
}

// Month and weekday names. A locale has up to 3 sets of each (format and stand-alone forms); patterns pick a set by letter:
// months M, L, O and weekdays w, c, e. A missing set is a copy of the first.
const MONTH_WITH = [{ day: "numeric" }, { year: "numeric" }, {}, { day: "numeric", year: "numeric" }, { weekday: "long", day: "numeric" }];
const DAY_WITH = [{ day: "numeric", month: "long" }, {}, { day: "numeric" }, { year: "numeric", month: "numeric", day: "numeric" }, { hour: "numeric" }];
function nameSetsOf(loc, type, withs, count, date) {
  const sets = [];
  for (const extra of withs) {
    const set = {};
    for (const [k, w] of [["n", "narrow"], ["s", "short"], ["l", "long"]]) set[k] = [...Array(count)].map((_, i) => part(fmt(loc, { [type]: w, ...extra }), date(i), type));
    if (!sets.some((x) => JSON.stringify(x) === JSON.stringify(set))) sets.push(set);
  }
  if (sets.length > 3) throw new Error(`${loc}: ${sets.length} ${type} sets`);
  while (sets.length < 3) sets.push(sets[0]);
  return sets;
}
function names(loc) {
  const nm = { months: nameSetsOf(loc, "month", MONTH_WITH, 12, (m) => at(m, 5)), days: nameSetsOf(loc, "weekday", DAY_WITH, 7, (d) => at(0, 7 + d)) };
  const h12 = fmt(loc, { hour: "numeric", hour12: true });
  nm.ap = [3, 15].map((h) => part(h12, at(0, 5, h), "dayPeriod"));
  nm.periods = null; // the day periods by hour of a `B` pattern, when the locale has one
  return nm;
}

// The hour symbol of a formatter: h (1-12), K (0-11), H (0-23) or k (1-24), from what it prints at 00:00 and 12:00.
function hourSym(f) {
  const z = part(f, at(0, 5, 0), "hour"),
    n = part(f, at(0, 5, 12), "hour");
  if (z === undefined) return "h";
  return +z === 12 ? "h" : +z === 24 ? "k" : +n === 0 ? "K" : "H";
}

// The width code of a month or weekday part: the first set of names that gives the formatter's text for every month or day.
function width(f, v, ref, sets, letters, type, date) {
  for (const [j, set] of sets.entries())
    for (const k of ["n", "s", "l"])
      if (set[k][ref] === v && set[k].every((x, i) => part(f, date(i), type) === x)) return letters[j] + k;
  throw new Error(`no names for ${type} ${JSON.stringify(v)} in ${JSON.stringify(f.resolvedOptions())}`);
}

function encode(f, parts, nm) {
  let out = "";
  const hs = hourSym(f);
  for (const p of parts) {
    const v = p.value;
    switch (p.type) {
      case "literal":
        if (v.includes("{")) throw new Error("brace in " + v);
        out += v;
        break;
      case "weekday":
        out += "{" + width(f, v, 5, nm.days, "wce", "weekday", (i) => at(0, 7 + i)) + "}";
        break;
      case "month":
        out += "{" + (v === "1" ? "M1" : v === "01" ? "M2" : width(f, v, 0, nm.months, "MLO", "month", (i) => at(i, 5))) + "}";
        break;
      case "year":
        out += "{y" + (v === "2024" ? "1" : v === "24" ? "2" : bad(p)) + "}";
        break;
      case "day":
        out += "{d" + (v === "5" ? "1" : v === "05" ? "2" : bad(p)) + "}";
        break;
      case "hour":
      case "minute":
      case "second": {
        const want = {
          hour: ["3", "03"],
          minute: ["4", "04"],
          second: ["7", "07"],
        }[p.type];
        out +=
          "{" +
          (p.type === "hour" ? hs : p.type[0]) +
          (v === want[0] ? "1" : v === want[1] ? "2" : bad(p)) +
          "}";
        break;
      }
      case "dayPeriod": {
        const by = [...Array(24)].map((_, h) =>
          part(f, at(0, 5, h), "dayPeriod"),
        );
        if (by.every((x, h) => x === nm.ap[+(h >= 12)])) {
          out += "{a1}";
          break;
        }
        if (
          by.some(
            (x, h) =>
              x !== part(f, new Date(Date.UTC(2024, 0, 5, h, 30)), "dayPeriod"),
          )
        )
          bad(p);
        if (nm.periods && nm.periods.join() !== by.join()) bad(p);
        nm.periods = by;
        out += "{B1}";
        break;
      }
      case "timeZoneName":
        out += "{z1}";
        break;
      default:
        bad(p);
    }
  }
  return out;
}
function bad(p) {
  throw new Error("unexpected part " + JSON.stringify(p));
}

// The fields of a zone name in the offset form: [prefix, sign, suffix] for short +, short -, long +, long -; the separator of
// hours and minutes; the name at offset 0; the short and long names of UTC.
function zoneForm(loc) {
  const name = (zone, kind) =>
    part(fmt(loc, { timeZone: zone, timeZoneName: kind }), REF, "timeZoneName");
  const split = (s) => {
    const m = /^(.*?)([+\-−])(\d+)(?:([:.])(\d\d))?(.*)$/su.exec(s);
    if (!m) throw new Error(`${loc}: ${s}`);
    return m;
  };
  // [prefix, sign, suffix, text after the minutes] for short +, short -, long +, long -
  const forms = [];
  for (const kind of ["shortOffset", "longOffset"])
    for (const [whole, half] of [["Etc/GMT-7", "Asia/Kolkata"], ["Etc/GMT+3", "Pacific/Marquesas"]]) {
      const w = split(name(whole, kind)), h = split(name(half, kind));
      const suf = kind === "shortOffset" ? w[6] : "";
      if (!h[6].endsWith(suf)) throw new Error(`${loc}: ${h[0]}`);
      forms.push([w[1], w[2], suf, h[6].slice(0, h[6].length - suf.length)]);
    }
  const sep = split(name("Asia/Kolkata", "longOffset"))[4];
  const form = {
    forms,
    sep,
    zero: name("Etc/GMT", "shortOffset"),
    utc: [name("UTC", "short"), name("UTC", "long")],
  };
  // check the form against Node for whole and half hours
  for (const off of [-12, -9.5, -3, -1, 1, 5.5, 5.75, 7, 14]) {
    const m = Math.round(Math.abs(off) * 60),
      neg = off < 0;
    for (const long of [false, true]) {
      const [pre, sign, suf, after] = forms[+long * 2 + +neg];
      const hh = long
        ? String((m / 60) | 0).padStart(2, "0")
        : String((m / 60) | 0);
      const mine =
        pre +
        sign +
        hh +
        (long || m % 60 ? sep + String(m % 60).padStart(2, "0") + after : "") +
        suf;
      const zone = Number.isInteger(off)
        ? `Etc/GMT${neg ? "+" : "-"}${Math.abs(off)}`
        : {
            "-9.5": "Pacific/Marquesas",
            5.5: "Asia/Kolkata",
            5.75: "Asia/Kathmandu",
          }[off];
      const node = new Intl.DateTimeFormat(loc, {
        timeZone: zone,
        timeZoneName: long ? "longOffset" : "shortOffset",
      })
        .formatToParts(REF)
        .find((p) => p.type === "timeZoneName").value;
      if (mine !== node)
        throw new Error(
          `${loc} ${off} ${long}: ${JSON.stringify(mine)} != ${JSON.stringify(node)}`,
        );
    }
  }
  return form;
}

// The text between the seconds and their fraction.
function fractionSep(loc) {
  const ps = fmt(loc, {
    hour: "numeric",
    minute: "numeric",
    second: "numeric",
    fractionalSecondDigits: 2,
  }).formatToParts(REF);
  const i = ps.findIndex((p) => p.type === "fractionalSecond");
  if (ps[i - 2].type !== "second" || ps[i - 1].type !== "literal")
    throw new Error(loc + " fraction");
  return ps[i - 1].value;
}

const date = [],
  time = [],
  join = [],
  exc = [],
  style = [],
  hcs = [],
  nameSets = [],
  locNames = [],
  zones = [],
  fracs = [];
for (const loc of LOCALES) {
  const nm = names(loc);
  const dRow = [],
    jRow = [],
    dOut = [];
  for (let i = 0; i < 216; i++) {
    const o = dateOpts(i);
    if (!o) {
      dRow.push(0);
      jRow.push(0);
      dOut.push(null);
      continue;
    }
    const f = fmt(loc, o);
    dRow.push(intern(encode(f, f.formatToParts(REF), nm)));
    dOut.push(f.format(REF));
    jRow.push(0);
  }
  const tRow = [],
    tOut = [];
  for (let i = 0; i < 108; i++) {
    const o = timeOpts(i);
    if (!o) {
      tRow.push(0);
      tOut.push(null);
      continue;
    }
    const f = fmt(loc, o);
    tRow.push(intern(encode(f, f.formatToParts(REF), nm)));
    tOut.push(f.format(REF));
  }
  // date + time: the date, the joiner that most pairs use, the time; else a whole pattern in the exceptions
  const li = LOCALES.indexOf(loc);
  for (let di = 1; di < 216; di++) {
    if (!dOut[di]) continue;
    const joins = new Map();
    const whole = [];
    for (let ti = 1; ti < 108; ti++) {
      if (!tOut[ti]) continue;
      const f = fmt(loc, { ...dateOpts(di), ...timeOpts(ti) });
      const all = f.format(REF);
      whole.push([ti, all, f]);
      for (const [rev, a, b] of [[0, dOut[di], tOut[ti]], [1, tOut[ti], dOut[di]]]) {
        const i = all.indexOf(a), k = all.indexOf(b, i + a.length);
        if (i < 0 || k < 0) continue;
        const j = JSON.stringify([rev, all.slice(0, i), all.slice(i + a.length, k), all.slice(k + b.length)]);
        joins.set(j, (joins.get(j) || 0) + 1);
      }
    }
    // the most common glue; rev is 1 when the time comes first
    const [rev, ...best] = JSON.parse([...joins].sort((a, b) => b[1] - a[1])[0]?.[0] ?? '[0, "", ", ", ""]');
    const glue = (d, t) => best[0] + (rev ? t : d) + best[1] + (rev ? d : t) + best[2];
    jRow[di] = joiner(best) | (rev ? 0x80 : 0);
    if (ENGLISH.includes(loc) && jRow[di] > 1)
      throw new Error("joiner " + JSON.stringify(best));
    for (const [ti, all, f] of whole) {
      if (all === glue(dOut[di], tOut[ti])) continue;
      exc.push([
        (li << 16) | (di << 7) | ti,
        intern(encode(f, f.formatToParts(REF), nm)),
      ]);
    }
  }
  const sRow = [];
  for (let hc = 0; hc < 4; hc++) {
    const r = [];
    for (let ds = 0; ds < 5; ds++)
      for (let ts = 0; ts < 5; ts++) {
        if (!ds && !ts) {
          r.push(0);
          continue;
        }
        const f = fmt(loc, {
          dateStyle: STY[ds],
          timeStyle: STY[ts],
          hourCycle: HC[hc],
        });
        r.push(intern(encode(f, f.formatToParts(REF), nm)));
      }
    sRow.push("[" + r.join(", ") + "]");
  }
  // resolved hour cycle for hour12 (undefined, true, false) x hourCycle (undefined, h11, h12, h23, h24)
  const hRow = [];
  for (const h12 of [undefined, true, false])
    for (const hc of [undefined, ...HC])
      hRow.push(
        HC.indexOf(
          fmt(loc, {
            hour: "numeric",
            hour12: h12,
            hourCycle: hc,
          }).resolvedOptions().hourCycle,
        ),
      );
  date.push(dRow);
  time.push(tRow);
  join.push(jRow);
  style.push(sRow);
  hcs.push(hRow);
  const key = JSON.stringify(nm);
  let ni = nameSets.findIndex((s) => JSON.stringify(s) === key);
  if (ni < 0) {
    ni = nameSets.length;
    nameSets.push(nm);
  }
  locNames.push(ni);
  zones.push(zoneForm(loc));
  fracs.push(fractionSep(loc));
}

function dateOpts(i) {
  const d = i % 3,
    m = Math.floor(i / 3) % 6,
    y = Math.floor(i / 18) % 3,
    w = Math.floor(i / 54);
  if (!w && !y && !m && !d) return null;
  return { weekday: W[w], year: Y[y], month: MO[m], day: D[d] };
}
function timeOpts(i) {
  const s = i % 3,
    mi = Math.floor(i / 3) % 3,
    h = Math.floor(i / 9) % 3,
    hc = Math.floor(i / 27);
  if (!h && !mi && !s) return null;
  return { hour: N[h], minute: N[mi], second: N[s], hourCycle: HC[hc] };
}

exc.sort((a, b) => a[0] - b[0]);
const text = [...pool.keys()];
let ats = [0],
  all = "";
for (const t of text) {
  all += t;
  ats.push(Buffer.byteLength(all));
}
const rs = (s) =>
  JSON.stringify(s).replace(/\\u([0-9a-f]{4})/g, (_, h) => "\\u{" + h + "}");
const rows = (a) => a.map((r) => "    [" + r.join(", ") + "],").join("\n");
const n = LOCALES.length;
const nameRow = (s) => [
  ...s.months[0].n, ...s.months[0].s, ...s.months[0].l, ...s.days[0].n, ...s.days[0].s, ...s.days[0].l, ...s.ap,
  ...[1, 2].flatMap((j) => [...s.months[j].n, ...s.months[j].s, ...s.months[j].l]),
  ...[1, 2].flatMap((j) => [...s.days[j].n, ...s.days[j].s, ...s.days[j].l]),
  ...(s.periods || Array(24).fill("")),
];
let o = `// Generated by tools/js/intl_gen.mjs from Node ${process.version} (ICU ${process.versions.icu}, CLDR ${process.versions.cldr}). Do not edit.
// Date and time patterns and names (CLDR data, Unicode license: data/unicode/LICENSE.txt). The format is in the generator.

/// Supported locales, in the order of the rows below. The first is the default. The first \`ENGLISH\` locales have data for
/// every \`Intl\` constructor.
pub const LOCALES: [&str; ${n}] = [${LOCALES.map(rs).join(", ")}];
pub const ENGLISH: u8 = ${ENGLISH.length};
/// All patterns, one after the other. Pattern \`i\` is \`POOL[AT[i]..AT[i + 1]]\`; pattern 0 is empty.
pub const POOL: &str = ${rs(all)};
pub const AT: [u32; ${ats.length}] = [${ats.join(", ")}];
/// Date pattern by locale and date index (weekday * 54 + year * 18 + month * 3 + day; each 0 is "absent").
pub const DATE: [[u16; 216]; ${n}] = [
${rows(date)}
];
/// The glue of a date and a time: the text before, between and after them.
pub const JOINERS: [[&str; 3]; ${joiners.length}] = [${joiners.map((j) => "[" + j.map(rs).join(", ") + "]").join(", ")}];
/// Joiner of a date and a time by locale and date index: an index of \`JOINERS\`, plus 0x80 when the time comes first.
pub const JOIN: [[u8; 216]; ${n}] = [
${rows(join)}
];
/// Time pattern by locale and time index (hour cycle * 27 + hour * 9 + minute * 3 + second; hour cycle 0 h11, 1 h12, 2 h23, 3 h24).
pub const TIME: [[u16; 108]; ${n}] = [
${rows(time)}
];
/// Date and time pairs that are not date + joiner + time: (locale << 16 | date << 7 | time, pattern), sorted.
pub const EXCEPT: [(u32, u16); ${exc.length}] = [${exc.map(([k, p]) => `(${k}, ${p})`).join(", ")}];
/// \`dateStyle\` and \`timeStyle\` patterns by locale, hour cycle, and dateStyle * 5 + timeStyle (0 none, 1 full, 2 long, 3 medium,
/// 4 short).
pub const STYLE: [[[u16; 25]; 4]; ${n}] = [
${rows(style)}
];
/// Resolved hour cycle (0 h11, 1 h12, 2 h23, 3 h24) by locale and hour12 (none, true, false) * 5 + hourCycle (none, h11, h12, h23, h24).
pub const HOUR_CYCLE: [[u8; 15]; ${n}] = [
${rows(hcs)}
];
/// Names: 12 months narrow, short, long (M); 7 weekdays (Sunday first) narrow, short, long (w); AM, PM; the months of L and O
/// (at 59 and 95); the weekdays of c and e (at 131 and 152); the day periods of \`B\` by hour (at 173, "" when the locale has none).
pub const NAMES: [[&str; 197]; ${nameSets.length}] = [
${nameSets.map((s) => "    [" + nameRow(s).map(rs).join(", ") + "],").join("\n")}
];
/// The names row of each locale.
pub const LOCALE_NAMES: [u8; ${n}] = [${locNames.join(", ")}];
/// The text between the seconds and their fraction, by locale.
pub const FRACTION: [&str; ${n}] = [${fracs.map(rs).join(", ")}];
/// The offset form of a zone name by locale: prefix, sign, suffix and the text after the minutes for short +, short -, long +,
/// long -; the separator of
/// hours and minutes; the name at offset 0; the short and long names of UTC.
pub const ZONE_FORM: [[&str; 20]; ${n}] = [
${zones.map((z) => "    [" + [...z.forms.flat(), z.sep, z.zero, ...z.utc].map(rs).join(", ") + "],").join("\n")}
];
`;
process.stdout.write(o);
console.error(
  `patterns ${pool.size}, pool bytes ${Buffer.byteLength(all)}, exceptions ${exc.length}, name sets ${nameSets.length}, joiners ${joiners.length}`,
);
