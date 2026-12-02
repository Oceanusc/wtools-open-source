use chrono::{DateTime, Datelike, Local, Timelike};

pub(crate) struct Schedule {
    fields: Vec<Field>,
}

struct Field {
    values: Vec<bool>,
    wildcard: bool,
}

impl Schedule {
    pub(crate) fn parse(source: &str) -> Result<Self, String> {
        let parts: Vec<_> = source.split_whitespace().collect();
        if parts.len() != 5 || source.len() > 256 {
            return Err("Cron 需要五个字段：分钟 小时 日期 月份 星期".into());
        }
        let bounds = [(0, 59), (0, 23), (1, 31), (1, 12), (0, 7)];
        let fields = parts
            .iter()
            .zip(bounds)
            .map(|(part, (min, max))| Field::parse(part, min, max))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { fields })
    }

    pub(crate) fn matches(&self, now: DateTime<Local>) -> bool {
        let weekday = now.weekday().num_days_from_sunday() as usize;
        let dom = self.fields[2].values[now.day() as usize];
        let dow = self.fields[4].values[weekday] || (weekday == 0 && self.fields[4].values[7]);
        let day_matches = if self.fields[2].wildcard || self.fields[4].wildcard {
            dom && dow
        } else {
            dom || dow
        };
        self.fields[0].values[now.minute() as usize]
            && self.fields[1].values[now.hour() as usize]
            && self.fields[3].values[now.month() as usize]
            && day_matches
    }
}

impl Field {
    fn parse(source: &str, min: usize, max: usize) -> Result<Self, String> {
        let mut values = vec![false; max + 1];
        let invalid = || format!("无效的 Cron 字段 {source}，允许范围为 {min}–{max}");
        for part in source.split(',') {
            let (range, step) = match part.split_once('/') {
                Some((range, step)) => (range, step.parse::<usize>().map_err(|_| invalid())?),
                None => (part, 1),
            };
            if step == 0 || step > max + 1 {
                return Err(invalid());
            }
            let (start, end) = if range == "*" {
                (min, max)
            } else if let Some((start, end)) = range.split_once('-') {
                (
                    start.parse().map_err(|_| invalid())?,
                    end.parse().map_err(|_| invalid())?,
                )
            } else {
                if part.contains('/') {
                    return Err(invalid());
                }
                let value = range.parse().map_err(|_| invalid())?;
                (value, value)
            };
            if start < min || end > max || start > end {
                return Err(invalid());
            }
            for value in (start..=end).step_by(step) {
                values[value] = true;
            }
        }
        Ok(Self {
            values,
            wildcard: source.contains('*'),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn validates_fields_and_matches_steps_ranges_lists_and_sunday() {
        for value in [
            "* * * *",
            "60 * * * *",
            "*/0 * * * *",
            "* * 0 * *",
            "* * * 13 *",
            "* * * * 8",
            "2/3 * * * *",
        ] {
            assert!(Schedule::parse(value).is_err(), "{value}");
        }
        let now = Local.with_ymd_and_hms(2026, 11, 29, 10, 30, 0).unwrap();
        assert!(Schedule::parse("*/15 9-11 1,29 11 7").unwrap().matches(now));
        assert!(!Schedule::parse("*/20 * * * *").unwrap().matches(now));
        assert!(Schedule::parse("30 10 1 * 0").unwrap().matches(now));
        assert!(!Schedule::parse("30 10 * * 1").unwrap().matches(now));
    }
}
