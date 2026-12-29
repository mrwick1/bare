# A module is downloaded once

2026-12-29

Every module script of a page was downloaded twice, one file at a time. Four causes:

- The loader keeps a running download under its kind and its URL. A split document waited for a module script under the kind `Script`, but the code that runs the script asked for the kind `Module`. The first download was dropped and the page thread waited for a second one.
- The downloads of the `<link rel=modulepreload>` links of the document had the same wrong kind. No import found them.
- A `modulepreload` link that a script adds had the wrong kind too. Vite adds such a link for each file of a route and calls `import()` in the same task.
- `relList.supports('modulepreload')` gave false. The fallback of Vite then downloaded each link again with `fetch`.

Now all of them use the kind `Module` and `supports` gives true. An `import()` first starts the links that the page added, so the files of all levels of the graph download together. A link for a module that has run downloads nothing.

A classic script and a module script with the same URL are still two requests, as in Chrome.

## Test pages

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Local server, 40 ms for each file, HTTP/1.1. Median of 5 runs by turns. Before is main de5219a7e. The time is that of a `wait js` step, which checks every 100 ms after a while.

| Page | ms | Requests | KiB | M instructions |
| --- | ---: | ---: | ---: | ---: |
| 50 module scripts | 2,308 → 406 | 101 → 51 | | 35.2 → 20.5 |
| 10 module scripts | 505 → 104 | 21 → 11 | | 13.5 → 11.2 |
| a chain of 20 modules with `modulepreload` links | 967 → 268 | 41 → 21 | 783 → 392 | 19.7 → 17.7 |
| the same chain, links and `import()` from a script | 822 → 168 | 21 → 21 | 391 → 391 | 15.7 → 16.9 |
| 1 module script of 1 MB | 105 → 106 | 3 → 2 | 1,953 → 977 | 53.1 → 52.5 |
| 1 `defer` script | 103 → 104 | 2 → 2 | | 8.96 → 8.96 |
| no script | 3 → 3 | 1 → 1 | | 8.52 → 8.52 |

The spread of the instructions is below 1.5%. The `import()` page costs 8% more instructions, for the workers that download in parallel.

## Real sites

`open`, then a screenshot. Median of 3 runs by turns.

| Site | ms | KiB | Requests |
| --- | ---: | ---: | ---: |
| linear.app | 11,001 → 3,128 | 3,503 → 3,492 | 406 → 404 |
| nuxt.com | 2,785 → 1,932 | 1,794 → 951 | 168 → 102 |
| excalidraw.com | 1,430 → 1,250 | 1,495 → 832 | 18 → 15 |
| vite.dev | 1,662 → 1,386 | 1,221 → 1,218 | 52 → 51 |
| vuejs.org | 1,277 → 1,213 | 508 → 508 | 51 → 51 |
| github.com | 5,986 → 6,195 | 2,654 → 2,654 | 106 → 104 |
| www.shopify.com | 6,094 → 6,313 | 1,392 → 1,364 | 114 → 112 |

The times of github.com and www.shopify.com change by a few hundred ms from run to run.

## Not done

- `import()` and the imports of a module still hold the page until their files are in.
- `relList.supports` gives false for `prefetch`, `preconnect` and `dns-prefetch`. Chrome gives true.
