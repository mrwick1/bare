# Held-out control selection

Freeze these gates before evaluating fixtures. A live fallback needs at least
a 10 percentage point top-1 gain over default ranked find, zero picks on
absent-target cases, p95 of at most twice the one-session baseline find RTT
with an absolute ceiling of 250 ms, and peak RSS overhead of at most 25% of
the one-session MCP baseline. Apply all gates. The latency allowance limits
the cost of one extra attempt. The RSS allowance limits the impact on session
density. Measure local model startup in the offline run. A small synthetic
corpus is a screening gate. It cannot establish live accuracy.

Each labeled fixture describes a synthetic site and lists the controls in DOM
order. Feature columns match drive's query word overlap with the role, name,
and nearest semantic context. Indexes use zero-based DOM order. A null label
means the requested control is absent. The offline model sees the same
ordered candidate text for every case, without the answer or features.
Training feedback comes from synthetic sites outside the held-out set.
