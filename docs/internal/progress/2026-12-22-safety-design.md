# Safety step 1: the M4 design

Design: [design-safety.md](../design-safety.md). Tracker: [daily-browser.md](../daily-browser.md), M4.

## Change

A design document for HSTS, certificate revocation and the sandbox. No code.

## Measurements used

- `revoked.badssl.com`: Let's Encrypt YE1 certificate, no OCSP staple, no OCSP URL, CRL `http://ye1.c.lencr.org/39.crl`: 148,740 bytes, 3,287 serials, valid 9 days.
- The Chromium preload list: 98,069 entries, 1.5 MB of names.

## Not tested

Nothing is built yet.
