# Timeout Configuration

Timeouts bound how long a request may take before it is abandoned.

## Request Timeout

The default request timeout is 30 seconds. Long-running operations should use
a larger timeout or run asynchronously.

## Connection Timeout

The connection timeout is 5 seconds. It bounds only the TCP handshake, not the
whole request.

## Webhook Timeout

A webhook timeout fires when the receiving endpoint does not acknowledge the
delivery in time. The delivery is then retried according to the retry policy.

## Retry Budget

A retry budget caps the total time spent on retries so that a degraded
dependency cannot exhaust the caller.
