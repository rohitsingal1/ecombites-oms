//! Token-bucket throttling per SP-API operation, plus exponential backoff for HTTP 429.
//! Rates are requests per second as published by Amazon; floats are fine here (not money).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use tokio::sync::Mutex;

#[derive(Debug, Clone, Copy)]
pub struct Limit {
    pub rate_per_sec: f64,
    pub burst: f64,
}

struct Bucket {
    limit: Limit,
    tokens: f64,
    last: Instant,
}

impl Bucket {
    fn new(limit: Limit) -> Self {
        Self {
            limit,
            tokens: limit.burst,
            last: Instant::now(),
        }
    }

    /// Take one token; returns how long to wait first (zero if available now).
    fn take(&mut self, now: Instant) -> Duration {
        let elapsed = now.saturating_duration_since(self.last).as_secs_f64();
        self.last = now;
        self.tokens = (self.tokens + elapsed * self.limit.rate_per_sec).min(self.limit.burst);
        self.tokens -= 1.0;
        if self.tokens >= 0.0 {
            Duration::ZERO
        } else {
            Duration::from_secs_f64(-self.tokens / self.limit.rate_per_sec)
        }
    }
}

/// One bucket per operation name, e.g. "getMarketplaceParticipations".
#[derive(Default)]
pub struct RateLimiter(Mutex<HashMap<&'static str, Bucket>>);

impl RateLimiter {
    pub async fn acquire(&self, op: &'static str, limit: Limit) {
        let wait = {
            let mut m = self.0.lock().await;
            m.entry(op)
                .or_insert_with(|| Bucket::new(limit))
                .take(Instant::now())
        };
        if !wait.is_zero() {
            tracing::info!("waiting {:.1}s for the {op} rate limit", wait.as_secs_f64());
            tokio::time::sleep(wait).await;
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Backoff {
    pub base: Duration,
    pub max: Duration,
    pub retries: u32,
}

impl Default for Backoff {
    fn default() -> Self {
        Self {
            base: Duration::from_secs(2),
            max: Duration::from_secs(60),
            retries: 5,
        }
    }
}

impl Backoff {
    /// Delay before retry `attempt` (0-based): base·2^attempt, capped, with up to 25% jitter.
    /// `retry_after` from Amazon wins if it is longer.
    pub fn delay(&self, attempt: u32, retry_after: Option<Duration>) -> Duration {
        let exp = self
            .base
            .saturating_mul(1u32 << attempt.min(16))
            .min(self.max);
        let mut r = [0u8; 2];
        let _ = getrandom::getrandom(&mut r);
        let jitter = exp.mul_f64(f64::from(u16::from_le_bytes(r)) / f64::from(u16::MAX) * 0.25);
        (exp + jitter).max(retry_after.unwrap_or(Duration::ZERO))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bucket_allows_burst_then_waits() {
        let lim = Limit {
            rate_per_sec: 0.5,
            burst: 2.0,
        };
        let mut b = Bucket::new(lim);
        let t0 = b.last;
        assert_eq!(b.take(t0), Duration::ZERO);
        assert_eq!(b.take(t0), Duration::ZERO);
        // third request needs one token at 0.5/s → 2 s
        assert_eq!(b.take(t0), Duration::from_secs(2));
        // after 10 s the bucket refills to burst (2), minus the debt
        let t1 = t0 + Duration::from_secs(10);
        assert_eq!(b.take(t1), Duration::ZERO);
    }

    #[test]
    fn backoff_grows_and_caps() {
        let b = Backoff {
            base: Duration::from_secs(1),
            max: Duration::from_secs(8),
            retries: 5,
        };
        let d0 = b.delay(0, None);
        assert!(d0 >= Duration::from_secs(1) && d0 <= Duration::from_millis(1250));
        let d3 = b.delay(3, None);
        assert!(d3 >= Duration::from_secs(8) && d3 <= Duration::from_secs(10));
        let d10 = b.delay(10, None);
        assert!(d10 <= Duration::from_secs(10));
        assert!(b.delay(0, Some(Duration::from_secs(30))) >= Duration::from_secs(30));
    }
}
