//! Hand-rolled LAN token bucket for download-queue mutations (R37).
//!
//! No extra crate: each `(token label, client IP)` pair gets a bucket.
//! Burst is sized for a bulk-import click plus a short retry storm; refill
//! is slow enough that a runaway client cannot flood the queue worker.

use parking_lot::Mutex;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Tokens available immediately after idle.
pub const QUEUE_BURST: f64 = 30.0;
/// Tokens restored per second after the burst is spent.
pub const QUEUE_REFILL_PER_SEC: f64 = 1.0;

#[derive(Debug)]
struct Bucket {
    tokens: f64,
    last: Instant,
}

/// Process-local limiter shared by one LAN server generation.
#[derive(Debug, Default)]
pub struct QueueRateLimiter {
    buckets: Mutex<HashMap<String, Bucket>>,
}

impl QueueRateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Take one token for `key`. `Err(wait)` is the suggested Retry-After.
    pub fn try_take(&self, key: &str, now: Instant) -> Result<(), Duration> {
        let mut buckets = self.buckets.lock();
        let bucket = buckets.entry(key.to_string()).or_insert(Bucket {
            tokens: QUEUE_BURST,
            last: now,
        });
        refill(bucket, now);
        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            Ok(())
        } else {
            let missing = 1.0 - bucket.tokens;
            let secs = (missing / QUEUE_REFILL_PER_SEC).ceil().max(1.0);
            Err(Duration::from_secs(secs as u64))
        }
    }
}

fn refill(bucket: &mut Bucket, now: Instant) {
    let elapsed = now.saturating_duration_since(bucket.last).as_secs_f64();
    if elapsed > 0.0 {
        bucket.tokens = (bucket.tokens + elapsed * QUEUE_REFILL_PER_SEC).min(QUEUE_BURST);
        bucket.last = now;
    }
}

/// True for download-queue mutations that should be rate-limited.
pub fn is_queue_mutation(method: &axum::http::Method, path: &str) -> bool {
    use axum::http::Method;
    if !matches!(
        *method,
        Method::POST | Method::DELETE | Method::PUT | Method::PATCH
    ) {
        return false;
    }
    path == "/api/downloads"
        || path == "/api/downloads/bulk"
        || path == "/api/downloads/reorder"
        || path.starts_with("/api/downloads/")
        || path == "/api/media/record-livestream"
}

pub fn is_mutating(method: &axum::http::Method) -> bool {
    use axum::http::Method;
    matches!(
        *method,
        Method::POST | Method::DELETE | Method::PUT | Method::PATCH
    )
}

pub fn limiter_key(label: &str, ip: &str) -> String {
    format!("{label}|{ip}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn burst_then_limit_and_refill() {
        let limiter = QueueRateLimiter::new();
        let start = Instant::now();
        for _ in 0..QUEUE_BURST as usize {
            limiter.try_take("host|127.0.0.1", start).unwrap();
        }
        let wait = limiter
            .try_take("host|127.0.0.1", start)
            .expect_err("burst exhausted");
        assert!(wait >= Duration::from_secs(1));

        let later = start + Duration::from_secs(2);
        limiter
            .try_take("host|127.0.0.1", later)
            .expect("tokens refill over time");
    }

    #[test]
    fn keys_are_isolated() {
        let limiter = QueueRateLimiter::new();
        let now = Instant::now();
        for _ in 0..QUEUE_BURST as usize {
            limiter.try_take("tv|10.0.0.2", now).unwrap();
        }
        assert!(limiter.try_take("tv|10.0.0.2", now).is_err());
        limiter
            .try_take("phone|10.0.0.2", now)
            .expect("other token label has its own bucket");
        limiter
            .try_take("tv|10.0.0.3", now)
            .expect("other client IP has its own bucket");
    }

    #[test]
    fn queue_routes_are_classified() {
        use axum::http::Method;
        assert!(is_queue_mutation(&Method::POST, "/api/downloads"));
        assert!(is_queue_mutation(&Method::POST, "/api/downloads/bulk"));
        assert!(is_queue_mutation(&Method::POST, "/api/downloads/abc/pause"));
        assert!(is_queue_mutation(&Method::DELETE, "/api/downloads/abc"));
        assert!(!is_queue_mutation(&Method::GET, "/api/downloads"));
        assert!(!is_queue_mutation(&Method::POST, "/api/library/scan"));
        assert!(is_mutating(&Method::PATCH));
        assert!(!is_mutating(&Method::GET));
    }
}
