# The branches of a module graph load together

A module names its imports only in its text, so a graph loads level by level. The loader went down one branch to its end before it looked at the next
one: the files next to each other started together, but their own imports did not. The wait was the sum of the branches. In Chrome it is the longest chain.

Now the loader takes each file as soon as it is here, parses it and starts its imports. When all files are here, the graph is put together in the old
order, so the modules run in the same order and the same error is reported. `import()` calls of one task load together too.

Pages with bundles that name their files in `<link rel=modulepreload>` did not have this wait. Pages with no bundle have it: the dev server of Vite, import maps,
packages from a CDN.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. A local server waits before each reply. 3 runs each, time from the start of the page script to
the run of the last module. Base: main 6dcf26542. Chrome: 1 run.

| Graph | before | after | Chrome |
|---|---|---|---|
| 30 branches of 10 files, each branch on its own server, 50 ms | 15,270, 15,297, 15,323 ms | 592, 579, 575 ms | 1,161 ms |
| 10 branches of 5 files, 10 servers, 50 ms | 2,586, 2,594, 2,595 ms | 309, 312, 310 ms | - |
| 10 branches of 5 files, one server, 50 ms | 2,130, 2,133, 2,132 ms | 510, 509, 511 ms | 877 ms |
| 6 branches of 10 files, one server, 50 ms | 2,839, 2,846, 2,852 ms | 565, 564, 564 ms | 1,041 ms |
| 3 imports in each file, 5 levels (364 files), 5 ms | 755, 757, 760 ms | 364, 351, 343 ms | 3,094 ms |
| the same, no wait | 97, 96, 95 ms | 61, 62, 61 ms | - |
| 2 files, 50 ms | 101, 101, 101 ms | 103, 102, 102 ms | 147 ms |

One HTTP/1.1 server gets 6 requests at a time, so its rows are bound by that.

A React app on the dev server of Vite 8 (about 500 files), from the start of the process to the first effect of the app: 7,677, 7,682, 7,686 ms before and 2,074,
2,078, 2,044 ms after with 20 ms for each reply; 289, 287, 264 ms and 229, 264, 254 ms with none. Peak memory with none: 58, 58, 55 MiB before and 68, 68, 68 MiB
after. Hypothesis: the stacks of more download threads at once.

Real sites (one load each) show no clear change: linear.app, nuxt.com, vuejs.org, svelte.dev, lit.dev, astro.build, github.com, excalidraw.com, angular.dev, shopify.com. The
number of requests is the same or 1 to 3 lower. Peak memory of linear.app 165, 165, 163 and 152, 154, 160 MiB.

Pictures: 8 of the 10 are equal in every pixel. linear.app differed once, and was equal in 6 more shots of each build. angular.dev showed its cookie box in one of 6 shots.

Cost rows (`loader_load`, `preload_load`, `browser_load`, `resources_load`, `fetch_load`, 44 rows): one is over the rule, `loader_load modules 1` +1.38% (0.2 M
instructions; `modules 10` is -0.13%). Hypothesis: the row now starts download threads that it did not need before.

## Tests

`page_live_module_graph_tests.rs`: a server holds a file of one branch until it gets the request for the end of the other branch, for a script and for two
`import()` calls (both fail on main); the modules run in the order of the graph; the first error of the graph is the one that is reported, and a good module of that graph
loads later. 209 tests of the loader, the preloads and the live pages passed.
