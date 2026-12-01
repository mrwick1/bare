# MCP journey baseline

Built Bare release at `838ddb07dd34cb03f117248285a4a85c06325e24`.
The binary SHA-256 was
`c457ad61eac495e0a18d92a5266d7d38522f547be17a3032a736803161218e47`.
The host was Linux x86-64 with a Ryzen 9 5900HX and 16 logical CPUs.
Other work ran on the host. Treat the wall times as shared-host observations.
The benchmark uses only loopback traffic and synthetic data.

## Scripted round trips

Ran three fresh processes at each session count and 20 journeys per
session per repetition. Each fixture started from a seed in 1 through 20.
All 780 journeys passed at seven calls per success. There were 5,460
calls and zero failed or missing replies. Each row has one open, find and
close sample per journey and four act samples per journey. The act p95
includes the intentional wait. One-minute host load measured at run
boundaries ranged from 2.94 to 13.85.

| Sessions | Run | Journeys | Open p95 (ns) | Find p95 (ns) | Act p95 (ns) | Close p95 (ns) | Process peak RSS (KiB) |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 1 | 20 | 28,545,808 | 4,609,971 | 2,402,732,133 | 6,562,926 | 20,148 |
| 1 | 2 | 20 | 13,975,956 | 745,609 | 2,401,178,303 | 657,063 | 19,844 |
| 1 | 3 | 20 | 13,401,729 | 833,574 | 2,401,120,709 | 694,603 | 20,080 |
| 4 | 1 | 80 | 30,992,499 | 4,671,416 | 2,402,359,975 | 4,728,172 | 24,316 |
| 4 | 2 | 80 | 14,692,141 | 1,282,127 | 2,401,350,396 | 1,745,375 | 24,068 |
| 4 | 3 | 80 | 14,645,753 | 1,257,500 | 2,401,343,808 | 1,655,056 | 23,992 |
| 8 | 1 | 160 | 28,956,948 | 2,721,948 | 2,401,304,779 | 4,004,304 | 30,916 |
| 8 | 2 | 160 | 17,610,486 | 3,080,902 | 2,401,368,782 | 3,525,335 | 30,768 |
| 8 | 3 | 160 | 15,904,185 | 2,475,776 | 2,401,361,791 | 2,134,837 | 29,764 |

## Control selection

Plain MCP find scored 6 of 24 and default ranked find scored 18 of 24
in each of three repetitions. Each picked a distractor on
all six absent-target cases. The trainer's offline replay matched those
counts. The trained weights also scored 18 of 24 and picked distractors in all six absent-target
cases. The test covers six synthetic site groups with distinct labels from
three synthetic training groups. Each fixture has two to three candidates.
The selection results cover a small corpus of repeated control names.

Offline Qwen3 4B on CPU scored 6 of 24 in each of three repetitions. It
abstained on all six absent-target cases and got zero present targets right.
It returned a valid answer on all 72 calls. Startup-inclusive p95 varied
between 1.572 s and 3.758 s by repetition. Individual times ranged from
1.261 s to 8.220 s. Peak child-tree RSS ranged from 3,152,824 to 3,152,988 KiB.
The local model digest was
`sha256:3e4cb14174460404e7a233e531675303b2fbf7749c02f91864fe311ab6344e4f`.
The model failed the frozen accuracy, latency and memory gates. Keep it
offline. The benchmark and the Deck transport test used no provider calls
or tokens. Live agent token use remains unmeasured.

## Compatibility and recovery

One controlled workflow remains blocked. A same-origin popup opens and loads
in its own MCP session, but it has no `window.opener` and the parent never
receives its sign-in callback. The wrong-origin, explicit noopener and
close/reopen controls ran. Since the opener is absent, these controls do
not validate an active cross-origin route. The probe exits 1 on the pinned
build. See the bounded bridge proposal in [MCP.md](../../../tools/bench/MCP.md).

The controlled dropped-reply journey passed twice through the Deck browser
client source at `13bdb4cf`, Offstage v0.11.0-beta.19 and the pinned Bare.
The client sent one act. The fixture committed one approval. A stdio proxy
withheld the completed action reply. Deck returned `browser_disconnected`,
`action_status: unknown` and `next_action: inspect_page`. A separate open and
read succeeded. On Deck `64bb78b`, the same proxy observed two act requests.
The replay found no open page and made no second write in this fixture.

The harness compiled the exact Deck client source into a small local
driver. It ran the installed Offstage build in a private mount namespace
with the pinned Bare bound read-only at the installed path. The proxy
verified the executable hash through procfs. The test did not run the
deployed Deck app or a provider.

## Checks

The three targeted Python tests passed with `t`.
`cargo check --locked --release -p bare-mcp` passed.
The loopback checks used headless Bare via MCP. Live staging, the full suite
and the integrated-head release gate did not run here.

## Integrated release smoke

Built release binaries from `34b145b00c950338a4fb2ae42d98add117a26ee2`,
which includes scoped discovery, structured action observations, event
assertions and failure bundles. The MCP binary SHA-256 was
`ee58830d9e8515b382259301704100cbfd88d7183b519b31ab64db3e156a98a9`.

Ran three fresh processes at each session count with three journeys per
session. All 117 journeys passed. The ranking probe reproduced the baseline
scores and absent-target failures. The popup still opened without an opener.

The controlled Deck and Offstage path passed the dropped-reply probe with
the integrated binary. Deck sent one act and the fixture committed one
approval. Offstage also preserved scoped find and the structured action
changes after a delayed save. The host probe verified exact download bytes
and separate page state in two named sessions. The driver staging fixture
and MCP login and restore, upload, download and session isolation tests passed.
These checks used synthetic loopback traffic. Live staging, deployed Deck,
provider token usage and the full pilot release gate remain unverified.

## Popup callback follow-up

Built release Bare MCP at `dec341f154790fb51519e38d94c78da1a7dde511`.
The binary SHA-256 was
`bd12f7ea54932db9761d153fa2dbadb4d7c45cb43839c433568ef94042211636`.

The loopback popup probe passed over direct MCP and Offstage v0.11.0-beta.19.
The same-origin callback reached the original document. The route rejected
opener document access and cross-origin popups received no opener. Targeted
MCP tests also checked policy exclusions, navigation and session close.
The integrated host smoke passed scoped delayed save, file bytes and session
isolation. The Deck probe still committed one approval after a dropped reply.

This is evidence for a one-way same-origin callback between the opening
documents. Real identity providers, deployed Deck, live staging and the
full pilot release gate remain unverified.
