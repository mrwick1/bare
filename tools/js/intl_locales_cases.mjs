// Generate tools/fixtures/js/intl-locales-cases.txt: one JS expression and the text of its value in Node, separated by a tab.
// The test `bi_intl_locales_tests.rs` runs each expression in Vex and compares. Only Intl of this Node runs here.
//   node tools/js/intl_locales_cases.mjs > tools/fixtures/js/intl-locales-cases.txt
import { OTHER } from "./intl_locales.mjs";

const cases = [];
const add = (e) => {
  const v = (0, eval)(e);
  const s = typeof v === "string" ? v : JSON.stringify(v);
  if (/[\t\n]/.test(e + s)) throw new Error("tab or newline in " + e);
  cases.push(e + "\t" + s);
};
const q = JSON.stringify;
const D = "new Date(Date.UTC(2026, 11, 10, 18, 18, 38, 45))";
const D2 = "new Date(Date.UTC(2024, 0, 5, 3, 4, 7))";
const dates = [
  {},
  { dateStyle: "full" },
  { dateStyle: "long" },
  { dateStyle: "medium" },
  { dateStyle: "short" },
  { timeStyle: "medium" },
  { timeStyle: "short" },
  { dateStyle: "full", timeStyle: "short" },
  { dateStyle: "long", timeStyle: "medium" },
  { dateStyle: "short", timeStyle: "short", hour12: true },
  { month: "long" },
  { month: "short" },
  { month: "narrow" },
  { month: "long", year: "numeric" },
  { month: "long", day: "numeric" },
  { weekday: "long" },
  { weekday: "short" },
  { weekday: "long", day: "numeric", month: "long", year: "numeric" },
  { day: "2-digit", month: "2-digit", year: "numeric" },
  { year: "2-digit", month: "short" },
  { hour: "numeric", minute: "2-digit" },
  { hour: "numeric", hour12: true },
  { hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" },
  { hour: "numeric", minute: "numeric", hour12: true },
  { weekday: "short", hour: "numeric", minute: "numeric" },
  { month: "short", day: "numeric", hour: "numeric", minute: "numeric" },
  {
    hour: "numeric",
    minute: "numeric",
    second: "numeric",
    fractionalSecondDigits: 2,
  },
  { dateStyle: "medium", timeStyle: "long" },
];
const numbers = [
  ["{}", -1234567.891],
  ["{}", 0.5],
  ["{maximumFractionDigits: 0}", 1234.5],
  ["{minimumFractionDigits: 2}", 12],
  ["{useGrouping: false}", 12345.5],
  ['{signDisplay: "always"}', 3],
  ['{signDisplay: "exceptZero"}', -0.2],
  ['{style: "percent"}', -0.256],
  ['{style: "percent", maximumFractionDigits: 1}', 0.1234],
  ['{style: "currency", currency: "EUR"}', -1234.5],
  ['{style: "currency", currency: "USD"}', 9.99],
  ['{style: "currency", currency: "JPY"}', 1234],
  ['{style: "currency", currency: "IDR"}', 150000],
  ['{style: "currency", currency: "INR", currencyDisplay: "code"}', 42],
  ['{style: "currency", currency: "USD", currencyDisplay: "narrowSymbol"}', 5],
  ['{style: "currency", currency: "GBP", currencySign: "accounting"}', -3.5],
  ['{style: "currency", currency: "CHF", signDisplay: "always"}', 7],
  ["{}", NaN],
  ["{}", -Infinity],
  ["{}", 1e21],
];
for (const loc of OTHER) {
  for (const o of dates) {
    const opts = JSON.stringify({ ...o, timeZone: "UTC" }).replace(
      /"(\w+)":/g,
      "$1: ",
    );
    add(`new Intl.DateTimeFormat(${q(loc)}, ${opts}).format(${D})`);
  }
  // Zone names: UTC and offset zones. A named zone gets the offset form in bare (a known difference), and the option
  // `timeZoneName` falls back to en-US (see `bi_intl_locales_tests.rs`).
  add(
    `new Intl.DateTimeFormat(${q(loc)}, {dateStyle: "full", timeStyle: "full", timeZone: "UTC"}).format(${D2})`,
  );
  add(
    `new Intl.DateTimeFormat(${q(loc)}, {timeStyle: "long", timeZone: "Etc/GMT-7"}).format(${D2})`,
  );
  add(
    `new Intl.DateTimeFormat(${q(loc)}, {timeStyle: "full", timeZone: "Etc/GMT+3"}).format(${D2})`,
  );
  add(
    `new Intl.DateTimeFormat(${q(loc)}, {month: "long", day: "numeric", timeZone: "UTC"}).formatToParts(${D}).map(p => p.type + ":" + p.value).join("|")`,
  );
  add(
    `new Intl.DateTimeFormat(${q(loc)}, {hour: "numeric", minute: "numeric", hour12: true, timeZone: "UTC"}).formatToParts(${D2}).map(p => p.type + ":" + p.value).join("|")`,
  );
  add(`${D}.toLocaleDateString(${q(loc)}, {timeZone: "UTC"})`);
  add(`${D}.toLocaleTimeString(${q(loc)}, {timeZone: "UTC"})`);
  add(`${D}.toLocaleString(${q(loc)}, {timeZone: "UTC"})`);
  add(`new Intl.DateTimeFormat(${q(loc)}).resolvedOptions().locale`);
  add(
    `new Intl.DateTimeFormat(${q(loc)}, {hour: "numeric"}).resolvedOptions().hourCycle`,
  );
  for (const [o, x] of numbers)
    add(`new Intl.NumberFormat(${q(loc)}, ${o}).format(${x})`);
  add(
    `new Intl.NumberFormat(${q(loc)}, {style: "currency", currency: "EUR"}).formatToParts(-1234.5).map(p => p.type + ":" + p.value).join("|")`,
  );
  add(`(1234.5).toLocaleString(${q(loc)})`);
  // Bare bakes CLDR 49 plural rules and Node 22 has CLDR 47; CLDR 48 added "one" to vi cardinal and es ordinal
  if (loc !== "vi") {
    add(
      `[0, 1, 2, 3, 5, 11, 21, 22, 25, 101, 1.5].map(n => new Intl.PluralRules(${q(loc)}).select(n)).join()`,
    );
    add(
      `new Intl.PluralRules(${q(loc)}).resolvedOptions().pluralCategories.join()`,
    );
  }
  if (!loc.startsWith("es"))
    add(
      `[1, 2, 3, 4, 11].map(n => new Intl.PluralRules(${q(loc)}, {type: "ordinal"}).select(n)).join()`,
    );
}
add(
  `new Date("2026-12-10T18:18:38Z").toLocaleDateString("id-ID", {day: "2-digit", month: "2-digit", year: "numeric", timeZone: "Asia/Jakarta"})`,
);
add(
  `Intl.DateTimeFormat.supportedLocalesOf(["id-ID", "en-GB", "de-DE", "xx"])`,
);
add(`Intl.NumberFormat.supportedLocalesOf(["fr-CA", "pt-BR", "zh-Hant-TW"])`);
add(
  `new Intl.DateTimeFormat("zh-Hant", {dateStyle: "long", timeZone: "UTC"}).format(${D})`,
);
process.stdout.write(cases.join("\n") + "\n");
console.error(`${cases.length} cases`);
