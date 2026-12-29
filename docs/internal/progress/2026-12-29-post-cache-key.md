# A POST with an empty cache makes no cache key

`fetch_load post 10` grew by 4.7% with #1593. After each POST, the client forgets the stored replies of the URL: the plain one, and since
#1593 also the two of the CORS requests of the origin. It made three keys for that, also when nothing was stored. Now a client with no stored
reply returns before the first key.

Instructions (glibc, one run for each commit), before (888880c15) and after:

| Row | before | after | change |
|---|---|---|---|
| fetch_load post 1 | 25,335,434 | 24,590,384 | -2.9% |
| fetch_load post 10 | 146,429,515 | 138,912,439 | -5.1% |

The other 6 rows of `fetch_load` are within 0.04%.
