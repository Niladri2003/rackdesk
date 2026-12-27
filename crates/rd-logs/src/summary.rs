//! Counts the errors and warnings of a time range, for the overview of the
//! Logs app. It takes parsed lines and does no I/O. It keeps counts, and 1
//! message per fold key. It keeps no list of lines.

use rd_api::{LogBucket, LogLine, LogSourceSummary, LogSummary};
use std::collections::HashMap;

/// The most severe level that still counts as a warning. Lower numbers are
/// errors.
const WARNING: u8 = 4;
const ERROR: u8 = 3;
/// The most frequent message is cut after this many bytes.
const TOP_MESSAGE_BYTES: usize = 600;

/// The number of bars for a time range, by the table in the design: 12 of
/// 5 minutes, 24 of 1 hour, 28 of 6 hours.
fn bucket_count(since_secs: u32) -> u32 {
    match since_secs {
        0..=3_600 => 12,
        3_601..=86_400 => 24,
        _ => 28,
    }
}

struct Message {
    text: String,
    count: u32,
    first_ms: i64,
    last_ms: i64,
}

#[derive(Default)]
struct Source {
    errors: u32,
    warnings: u32,
    last_ms: i64,
    /// By level and fold key.
    messages: HashMap<(u8, String), Message>,
}

pub struct Summarizer {
    now_ms: i64,
    since_secs: u32,
    bucket_ms: i64,
    buckets: Vec<LogBucket>,
    sources: HashMap<String, Source>,
    oldest_ms: Option<i64>,
}

impl Summarizer {
    /// `now_ms` is the time of the read, in Unix milliseconds.
    pub fn new(now_ms: i64, since_secs: u32) -> Self {
        let count = bucket_count(since_secs);
        let bucket_ms = (i64::from(since_secs) * 1_000 / i64::from(count)).max(1);
        let start_ms = now_ms - bucket_ms * i64::from(count);
        let buckets = (0..i64::from(count))
            .map(|i| LogBucket {
                start_ms: start_ms + i * bucket_ms,
                errors: 0,
                warnings: 0,
            })
            .collect();
        Self {
            now_ms,
            since_secs,
            bucket_ms,
            buckets,
            sources: HashMap::new(),
            oldest_ms: None,
        }
    }

    /// Counts 1 line. A line of a level below a warning is not counted.
    pub fn add(&mut self, line: &LogLine) {
        self.oldest_ms = Some(self.oldest_ms.map_or(line.time_ms, |t| t.min(line.time_ms)));
        if line.level > WARNING {
            return;
        }
        let is_error = line.level <= ERROR;
        let first_start = self.buckets.first().map_or(self.now_ms, |b| b.start_ms);
        // A line with a time out of the range goes to the nearest bar.
        let index =
            ((line.time_ms - first_start) / self.bucket_ms).clamp(0, self.buckets.len() as i64 - 1);
        if let Some(bucket) = usize::try_from(index)
            .ok()
            .and_then(|i| self.buckets.get_mut(i))
        {
            if is_error {
                bucket.errors += 1;
            } else {
                bucket.warnings += 1;
            }
        }
        let source = self.sources.entry(line.source.clone()).or_default();
        if is_error {
            source.errors += 1;
        } else {
            source.warnings += 1;
        }
        source.last_ms = source.last_ms.max(line.time_ms);
        let message = source
            .messages
            .entry((line.level, line.fold.clone()))
            .or_insert_with(|| Message {
                text: String::new(),
                count: 0,
                first_ms: line.time_ms,
                last_ms: line.time_ms,
            });
        message.count += 1;
        // The text of the oldest line of the group, in any order of reading.
        if message.text.is_empty() || line.time_ms < message.first_ms {
            let mut end = line.message.len().min(TOP_MESSAGE_BYTES);
            while !line.message.is_char_boundary(end) {
                end -= 1;
            }
            message.text = line.message[..end].to_owned();
        }
        message.first_ms = message.first_ms.min(line.time_ms);
        message.last_ms = message.last_ms.max(line.time_ms);
    }

    /// `partial` is true when the read stopped at a limit, so older lines
    /// of the time range were not counted.
    pub fn finish(self, partial: bool) -> LogSummary {
        let mut sources: Vec<LogSourceSummary> = self
            .sources
            .into_iter()
            .filter_map(|(name, source)| {
                // The most frequent message. Of 2 with the same count: an
                // error before a warning, then the newer one.
                let ((_, _), top) = source.messages.into_iter().max_by(|a, b| {
                    (a.1.count, std::cmp::Reverse(a.0 .0), a.1.last_ms, &a.0 .1).cmp(&(
                        b.1.count,
                        std::cmp::Reverse(b.0 .0),
                        b.1.last_ms,
                        &b.0 .1,
                    ))
                })?;
                Some(LogSourceSummary {
                    source: name,
                    errors: source.errors,
                    warnings: source.warnings,
                    top_message: top.text,
                    top_count: top.count,
                    top_first_ms: top.first_ms,
                    top_last_ms: top.last_ms,
                    last_ms: source.last_ms,
                })
            })
            .collect();
        sources.sort_by(|a, b| {
            (b.errors, b.warnings, &a.source).cmp(&(a.errors, a.warnings, &b.source))
        });
        LogSummary {
            read_at_ms: self.now_ms,
            since_secs: self.since_secs,
            partial_since_ms: if partial { self.oldest_ms } else { None },
            bucket_secs: u32::try_from(self.bucket_ms / 1_000).unwrap_or(u32::MAX),
            buckets: self.buckets,
            sources,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fold_hash;

    fn line(secs_ago: i64, source: &str, level: u8, message: &str) -> LogLine {
        LogLine {
            time_ms: 100_000_000 - secs_ago * 1_000,
            source: source.into(),
            level,
            message: message.into(),
            fold: fold_hash(message),
        }
    }

    #[test]
    fn errors_and_warnings_are_counted_by_source_and_by_time() {
        let mut summary = Summarizer::new(100_000_000, 3_600);
        // Newest first, as the server reads them.
        for l in [
            line(
                10,
                "nginx.service",
                3,
                "upstream timed out, client: 10.0.0.7",
            ),
            line(
                20,
                "ssh.service",
                4,
                "Failed password for root from 203.0.113.7 port 40112",
            ),
            line(
                400,
                "nginx.service",
                3,
                "upstream timed out, client: 10.0.0.5",
            ),
            line(
                500,
                "nginx.service",
                2,
                "worker process exited on signal 11",
            ),
            line(600, "app.service", 6, "GET /api/status 200"),
            line(
                3_500,
                "ssh.service",
                4,
                "Failed password for root from 198.51.100.23 port 51000",
            ),
        ] {
            summary.add(&l);
        }
        let done = summary.finish(false);
        assert_eq!(done.partial_since_ms, None);
        assert_eq!((done.bucket_secs, done.buckets.len()), (300, 12));
        assert_eq!(done.buckets[0].start_ms, 100_000_000 - 3_600_000);
        // (errors, warnings) of the oldest bar and of the 2 newest.
        let bar = |i: usize| (done.buckets[i].errors, done.buckets[i].warnings);
        assert_eq!((bar(0), bar(10), bar(11)), ((0, 1), (2, 0), (1, 1)));

        // Errors first. A source without an error or a warning is left out.
        let names: Vec<&str> = done.sources.iter().map(|s| s.source.as_str()).collect();
        assert_eq!(names, ["nginx.service", "ssh.service"]);
        let nginx = &done.sources[0];
        assert_eq!((nginx.errors, nginx.warnings), (3, 0));
        // The 2 lines that differ in the address are 1 message, and its
        // text is that of the older line.
        assert_eq!(nginx.top_message, "upstream timed out, client: 10.0.0.5");
        assert_eq!(nginx.top_count, 2);
        assert_eq!(
            (nginx.top_first_ms, nginx.top_last_ms, nginx.last_ms),
            (99_600_000, 99_990_000, 99_990_000)
        );
        assert_eq!(done.sources[1].top_count, 2);
    }

    #[test]
    fn a_partial_read_says_how_far_back_it_went() {
        let mut summary = Summarizer::new(100_000_000, 86_400);
        summary.add(&line(10, "a.service", 3, "x"));
        summary.add(&line(700, "a.service", 6, "y"));
        let done = summary.finish(true);
        assert_eq!(done.partial_since_ms, Some(100_000_000 - 700_000));
        assert_eq!((done.bucket_secs, done.buckets.len()), (3_600, 24));
        assert_eq!(Summarizer::new(0, 604_800).finish(false).buckets.len(), 28);
    }
}
