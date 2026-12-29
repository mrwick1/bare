# A POST with an empty cache makes no cache key

`fetch_load post 10` grew by 4.7% with #1593. After each POST, the client forgets the stored replies of the URL: the plain one, and since
#1593 also the two of the CORS requests of the origin. It made three keys for that, also when nothing was stored. Now a client with no stored
reply returns before the first key.

Counts: see the table. One run for each allocator; the counts of two runs differ by less than 0.05%.

