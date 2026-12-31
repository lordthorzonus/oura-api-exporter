use chrono::{DateTime, TimeDelta, Utc};

/// Consecutive `[start, end]` ranges of at most `step` that cover `start..end`. `step` must
/// be positive.
pub fn time_chunks(
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    step: TimeDelta,
) -> Vec<(DateTime<Utc>, DateTime<Utc>)> {
    let mut chunks = Vec::new();
    let mut chunk_start = start;
    while chunk_start < end {
        // Near the end of chrono's range a whole step may not fit; the chunk then ends at `end`.
        let chunk_end = chunk_start
            .checked_add_signed(step)
            .map_or(end, |next| next.min(end));
        chunks.push((chunk_start, chunk_end));
        chunk_start = chunk_end;
    }
    chunks
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::strategies::{any_timestamp, duration_up_to};

    fn utc(timestamp: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(timestamp).unwrap().to_utc()
    }

    #[test]
    fn chunks_cover_the_range_without_gaps() {
        let chunks = time_chunks(
            utc("2024-01-01T00:00:00Z"),
            utc("2024-03-01T12:00:00Z"),
            TimeDelta::days(30),
        );

        assert_eq!(
            chunks,
            vec![
                (utc("2024-01-01T00:00:00Z"), utc("2024-01-31T00:00:00Z")),
                (utc("2024-01-31T00:00:00Z"), utc("2024-03-01T00:00:00Z")),
                (utc("2024-03-01T00:00:00Z"), utc("2024-03-01T12:00:00Z")),
            ]
        );
    }

    #[test]
    fn empty_range_has_no_chunks() {
        let now = utc("2024-01-01T00:00:00Z");
        assert!(time_chunks(now, now, TimeDelta::days(30)).is_empty());
    }

    proptest! {
        #[test]
        fn chunks_are_contiguous_steps_from_start_to_end(
            start in any_timestamp(),
            step in duration_up_to(TimeDelta::days(60)).prop_filter("positive", |step| *step > TimeDelta::zero()),
            steps in 0..200i32,
            rest in duration_up_to(TimeDelta::days(60)),
        ) {
            // Every chunk is one full step, except the last, so a long range would take
            // millions of chunks; this keeps it to a few hundred.
            let end = start
                .checked_add_signed(step * steps + rest)
                .unwrap_or(DateTime::<Utc>::MAX_UTC);

            let chunks = time_chunks(start, end, step);

            prop_assert_eq!(chunks.is_empty(), start == end);
            if let (Some(first), Some(last)) = (chunks.first(), chunks.last()) {
                prop_assert_eq!(first.0, start);
                prop_assert_eq!(last.1, end);
            }
            for (chunk_start, chunk_end) in &chunks {
                prop_assert!(chunk_start < chunk_end);
                prop_assert!(*chunk_end - *chunk_start <= step);
            }
            for pair in chunks.windows(2) {
                prop_assert_eq!(pair[0].1, pair[1].0);
            }
        }

        #[test]
        fn a_range_that_ends_before_it_starts_has_no_chunks(
            (start, end) in (any_timestamp(), any_timestamp())
                .prop_map(|(a, b)| (a.max(b), a.min(b))),
        ) {
            prop_assert!(time_chunks(start, end, TimeDelta::days(1)).is_empty());
        }
    }
}
