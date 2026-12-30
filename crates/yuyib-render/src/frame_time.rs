use std::time::Duration;

/// Summary of one series of durations from a single clock and workload.
/// Keep GPU timestamps, CPU submission and synchronous readbacks separate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameTimePercentiles {
    /// Number of observations, excluding any warmup discarded by the caller.
    pub samples: usize,
    /// Median. Half nanoseconds are rounded down.
    pub p50: Duration,
    /// Nearest-rank 95th percentile.
    pub p95: Duration,
    /// Nearest-rank 99th percentile.
    pub p99: Duration,
}

impl FrameTimePercentiles {
    /// Sorts the supplied observations in place without allocating. An empty
    /// series has no percentiles. Omit unavailable measurements instead of
    /// substituting zeroes or CPU timings.
    ///
    /// ```
    /// use std::time::Duration;
    /// use yuyib_render::FrameTimePercentiles;
    ///
    /// let mut times = [8, 3, 5, 6].map(Duration::from_millis);
    /// let p = FrameTimePercentiles::from_samples(&mut times).unwrap();
    /// assert_eq!(p.p50, Duration::from_micros(5500));
    /// assert_eq!(p.p99, Duration::from_millis(8));
    /// ```
    #[must_use]
    pub fn from_samples(times: &mut [Duration]) -> Option<Self> {
        let n = times.len();
        let last = n.checked_sub(1)?;
        times.sort_unstable();
        let lower = times[last / 2];
        let upper = times[n / 2];
        // ceil(n * 0.95) = n - floor(n / 20), without multiplying the length.
        Some(Self {
            samples: n,
            p50: lower + upper.abs_diff(lower) / 2,
            p95: times[last - n / 20],
            p99: times[last - n / 100],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_is_absent_and_a_real_zero_is_preserved() {
        assert_eq!(FrameTimePercentiles::from_samples(&mut []), None);
        let one = FrameTimePercentiles::from_samples(&mut [Duration::ZERO]).unwrap();
        assert_eq!(one.samples, 1);
        assert_eq!([one.p50, one.p95, one.p99], [Duration::ZERO; 3]);
    }

    #[test]
    fn median_does_not_overflow_or_round_up_half_a_nanosecond() {
        let lower = Duration::MAX.checked_sub(Duration::from_nanos(1)).unwrap();
        let mut pair = [Duration::MAX, lower];
        let stats = FrameTimePercentiles::from_samples(&mut pair).unwrap();
        assert_eq!(stats.p50, lower);
        assert_eq!(stats.p95, Duration::MAX);
        assert_eq!(stats.p99, Duration::MAX);
    }

    #[test]
    fn ranks_at_and_between_exact_hundredths() {
        for (n, median_us, p95, p99) in [
            (19, 10_000, 19, 19),
            (20, 10_500, 19, 20),
            (99, 50_000, 95, 99),
            (100, 50_500, 95, 99),
            (101, 51_000, 96, 100),
            (120, 60_500, 114, 119),
        ] {
            let mut data: Vec<_> = (1..=n).rev().map(Duration::from_millis).collect();
            let stats = FrameTimePercentiles::from_samples(&mut data).unwrap();
            assert!(data.is_sorted());
            assert_eq!(stats.samples, data.len());
            assert_eq!(stats.p50, Duration::from_micros(median_us));
            assert_eq!(stats.p95, Duration::from_millis(p95));
            assert_eq!(stats.p99, Duration::from_millis(p99));
        }
    }
}
