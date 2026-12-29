# The module scripts of a page load together

A page with several `<script type=module>` elements loaded the imports of the first one, ran it, and only then looked at the imports of the next one. The
wait was the sum of the scripts. In Chrome it is the longest one.

Now the first module script that runs also starts the files of the module scripts after it. The loader takes each file as soon as it is here and starts its
imports. A script waits only for its own files. The rest waits in a list for the next script. The scripts run in the same order as before. The files of later
scripts use at most half of the download window.

A second fault is gone: a script that another script imports was downloaded twice when the import came first. Now it is downloaded once.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. A local server waits before each reply. 3 runs each, time from the start of the page to the
run of the last module. Base: main aebf85f78.

| Page | before | after | Chrome |
|---|---|---|---|
| 10 module scripts, each with a chain of 5 files, 50 ms | 2,584, 2,589, 2,585 ms | 307, 307, 306 ms | 489, 493, 490 ms |
| 2 module scripts, the same, 50 ms | 558, 558, 559 ms | 305, 305, 305 ms | 475, 475, 474 ms |
| 1 module script, the same, 50 ms | 304, 304, 304 ms | 304, 305, 305 ms | - |
| 10 module scripts, no wait | 14, 14, 13 ms | 10, 11, 10 ms | 189, 226, 223 ms |

A React app on the dev server of Vite 8 (about 500 files, one own script and one of Vite), from the start of the process to the first effect of the app: 2,064, 2,010,
2,012 ms before and 1,976, 1,961, 1,955 ms after with 20 ms for each reply; 236, 233, 238 ms and 232, 235, 231 ms with none. Peak memory 66, 67, 63 MiB and
66, 64, 63 MiB.

Real sites (one load each) show no clear change, and the number of requests is the same: astro.build, github.com, svelte.dev, vite.dev, linear.app, theguardian.com, react.dev,
docs.astro.build, tailwindcss.com, angular.dev. Instructions of astro.build, github.com and docs.astro.build (3 loads each) are within the spread of two runs. These sites have
bundles, and few of them have more than one module script with imports of its own.

Pictures: 9 of the 10 are equal in every pixel. linear.app differed in 16 pixels once, and was equal in 5 more shots of each build.

Cost rows (`loader_load`, `preload_load`, 14 rows): two are over the rule. `loader_load modules 1` is +0.98% (glibc) and +1.12% (jemalloc), 0.14 M instructions. `modules 10` is
+2.04% and +1.52%, 0.7 M: 200 inline module scripts on one page, about 3,500 instructions for each one. A script is now read before its turn, and its result is kept until then.

## Tests

`page_live_module_scripts_tests.rs` (4 tests, all fail on main): the graphs of three scripts download together and each file once; a script does not wait for a file of a
later one; a script that another one imports downloads once; a script with a syntax error, a missing file or a missing import stops no other one. 291 tests of the loader, the
preloads, the live pages and the modules passed.
