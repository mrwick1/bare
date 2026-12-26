# Weekly check on live sites (package F2)

`tools/live/check.mjs` opens the 30 sites of `tools/live/sites.txt` in Bare and in headless Chrome. It compares the words that the page shows and keeps one screenshot of each browser. The head of the script gives the options and the meaning of each status. It is not a merge gate.

On archMachine the user timer `bare-live.timer` runs it each Sunday at 11:00 IST with the installed `bare-drive`. The reports are in `~/.local/share/bare-live`.

## First result

Main `108575b3`, archMachine, 5 sites at once, one run, 2 min 20 s: 22 ok, 5 less, 3 fail. In this run `npm` counted as "less", because Chrome got a bot wall. The script now gives `skip` for that.

| Site | Words | Cause |
| --- | --- | --- |
| Amazon, Notion | 0% | `ResizeObserver` stops the page when a padding is a percentage |
| IMDb | 0% | `(intermediate value).has is not a function` (the object is not known) |
| AWS docs | 2% | The parser has no fragment context for `html` |
| Airbnb | 5% | `cannot convert a value to a number` (the cause is not known) |
| New York Times | 52% | Not known |
| YouTube | 57% | Mostly other suggested videos (hypothesis) |

The words of Amazon and Notion are 0 because the page stopped before the script read them. Their first screens show.

## Not tested

- Windows and macOS.
- The words say nothing about the position of the text. The pictures are for a person.
