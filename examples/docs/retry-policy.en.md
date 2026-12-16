# Retry Policy

## Overview

A retry policy decides whether and when a failed request is attempted again.
This document describes the default policy used by the platform.

## Backoff

The default backoff is exponential with jitter. The first retry waits 1 second,
and each subsequent wait doubles the previous one, capped at 60 seconds.

## Idempotency

Retries are only safe when the receiver is idempotent. Use an idempotency key
to deduplicate deliveries.

## When Not To Retry

Do not retry on 4xx responses other than 408 and 429. Those indicate a bad
request, and repeating it will not help.
