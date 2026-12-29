# Names with IPv6 addresses on a machine with no IPv6

2026-12-27

Pages such as `https://go.dev/` sometimes failed with `connect failed: Network is unreachable`, and then failed for 30 s.

The DNS client asks for IPv4 and IPv6 addresses together. When one kind arrives, it waits only a short time for the other kind (50 to 500 ms). On a machine with no IPv6 route, an early IPv6 answer and a late IPv4 answer left only addresses that cannot be reached. The cache kept that answer for 30 s.

IPv6 addresses now end the wait only when the machine has a route to one of them. The check connects a UDP socket, which looks up the route and sends nothing. It runs once for each new name with an IPv6 answer. A name that has only IPv6 addresses still gives them, after the IPv4 answer (empty) arrives.

Cost: one more socket for each new name with an IPv6 answer. No cost row covers DNS.

Hypothesis: this also caused some of the "late" results of the page comparison tool.
