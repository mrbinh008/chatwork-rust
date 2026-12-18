//! Scheduled messages domain model, atomic JSON persistence, crash/missed recovery,
//! and local date/time formatting helpers.

use crate::domain::i18n::Language;
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

pub const SCHEDULED_MESSAGES_FILE_NAME: &str = "scheduled_messages.json";
/// Grace window (15 minutes) before an overdue pending/sending item is marked `Missed` on load.
pub const MISSED_GRACE_SECS: i64 = 900;

static SCHEDULED_ID_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Lifecycle state of a locally scheduled Chatwork message.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ScheduledMessageStatus {
    Pending,
    Sending,
    Missed,
    Failed(String),
}

/// A message scheduled to be sent to a specific Chatwork room at `scheduled_at` (Unix epoch seconds).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScheduledMessage {
    pub id: String,
    pub room_id: u64,
    pub room_name: String,
    pub body: String,
    pub scheduled_at: i64,
    pub created_at: i64,
    pub status: ScheduledMessageStatus,
}

/// Load scheduled messages from `AppConfig::data_dir()/scheduled_messages.json`,
/// reconciling crash-interrupted `Sending` entries and overdue (>15 min) `Pending` entries.
pub fn load_scheduled_messages() -> Vec<ScheduledMessage> {
    let dir = crate::config::AppConfig::data_dir();
    load_scheduled_messages_in_dir(&dir)
}

/// Load scheduled messages from `dir/scheduled_messages.json` with crash & missed recovery.
pub fn load_scheduled_messages_in_dir(dir: &Path) -> Vec<ScheduledMessage> {
    load_scheduled_messages_in_dir_at(dir, Utc::now().timestamp())
}

fn load_scheduled_messages_in_dir_at(dir: &Path, now: i64) -> Vec<ScheduledMessage> {
    let path = dir.join(SCHEDULED_MESSAGES_FILE_NAME);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let mut items: Vec<ScheduledMessage> = match serde_json::from_str(&raw) {
        Ok(list) => list,
        Err(err) => {
            tracing::warn!("Failed to parse {}: {err}", path.display());
            return Vec::new();
        }
    };

    reconcile_on_load(&mut items, now);
    items
}

fn reconcile_on_load(items: &mut [ScheduledMessage], now: i64) {
    let cutoff = now - MISSED_GRACE_SECS;
    for item in items.iter_mut() {
        match item.status {
            ScheduledMessageStatus::Sending => {
                if item.scheduled_at < cutoff {
                    item.status = ScheduledMessageStatus::Missed;
                } else {
                    item.status = ScheduledMessageStatus::Pending;
                }
            }
            ScheduledMessageStatus::Pending => {
                if item.scheduled_at < cutoff {
                    item.status = ScheduledMessageStatus::Missed;
                }
            }
            ScheduledMessageStatus::Missed | ScheduledMessageStatus::Failed(_) => {}
        }
    }
}

/// Atomically persist scheduled messages to `AppConfig::data_dir()/scheduled_messages.json`.
pub fn save_scheduled_messages(items: &[ScheduledMessage]) -> std::io::Result<()> {
    let dir = crate::config::AppConfig::data_dir();
    save_scheduled_messages_in_dir(&dir, items)
}

/// Atomically persist scheduled messages to `dir/scheduled_messages.json` via temp file + rename.
pub fn save_scheduled_messages_in_dir(
    dir: &Path,
    items: &[ScheduledMessage],
) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let json = serde_json::to_string_pretty(items)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;

    let seq = SCHEDULED_ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_path = dir.join(format!(
        "{SCHEDULED_MESSAGES_FILE_NAME}.{}.{seq}.tmp",
        std::process::id()
    ));
    let target_path = dir.join(SCHEDULED_MESSAGES_FILE_NAME);

    std::fs::write(&tmp_path, json.as_bytes())?;
    if let Err(err) = std::fs::rename(&tmp_path, &target_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

/// Generate a unique scheduled-message identifier (`sched-<epoch_ms>-<seq>`).
pub fn new_scheduled_id() -> String {
    let ms = Utc::now().timestamp_millis();
    let seq = SCHEDULED_ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("sched-{ms}-{seq:04x}")
}

/// Return Unix timestamp `mins` minutes from now.
pub fn preset_in_minutes(mins: i64) -> i64 {
    Local::now().timestamp() + mins * 60
}

/// Return Unix timestamp for tomorrow at 09:00 local time.
pub fn preset_tomorrow_9am() -> i64 {
    let tomorrow = Local::now().date_naive() + Duration::days(1);
    local_date_at_hm(tomorrow, 9, 0)
}

/// Return Unix timestamp for next Monday at 09:00 local time (strictly in the future).
pub fn preset_next_monday_9am() -> i64 {
    let today = Local::now().date_naive();
    let days_from_monday = today.weekday().num_days_from_monday() as i64;
    let days_until_next_monday = 7 - days_from_monday;
    let target = today + Duration::days(days_until_next_monday);
    local_date_at_hm(target, 9, 0)
}

fn local_date_at_hm(date: NaiveDate, hour: u32, minute: u32) -> i64 {
    let time = NaiveTime::from_hms_opt(hour, minute, 0).expect("valid fixed time");
    let naive = date.and_time(time);
    resolve_local_naive(naive)
}

fn resolve_local_naive(naive: chrono::NaiveDateTime) -> i64 {
    Local
        .from_local_datetime(&naive)
        .earliest()
        .or_else(|| Local.from_local_datetime(&naive).latest())
        .map(|dt| dt.timestamp())
        .unwrap_or_else(|| {
            // Rare DST spring-forward gap: nudge forward 1 hour to land on a valid local instant
            let nudged = naive + Duration::hours(1);
            Local
                .from_local_datetime(&nudged)
                .earliest()
                .map(|dt| dt.timestamp())
                .unwrap_or_else(|| naive.and_utc().timestamp())
        })
}

/// Parse local date (`YYYY-MM-DD`) and time (`HH:MM`, optionally `HH:MM:SS`) into a Unix timestamp.
pub fn parse_local_date_time(date_str: &str, time_str: &str) -> Result<i64, String> {
    let date = NaiveDate::parse_from_str(date_str.trim(), "%Y-%m-%d")
        .map_err(|_| "Ngày không hợp lệ (định dạng YYYY-MM-DD)".to_string())?;
    let t_trim = time_str.trim();
    let time = NaiveTime::parse_from_str(t_trim, "%H:%M")
        .or_else(|_| NaiveTime::parse_from_str(t_trim, "%H:%M:%S"))
        .map_err(|_| "Giờ không hợp lệ (định dạng HH:MM)".to_string())?;
    let naive = date.and_time(time);
    Ok(resolve_local_naive(naive))
}

/// Format a Unix timestamp into `(YYYY-MM-DD, HH:MM)` in the local timezone.
pub fn format_local_date_time(ts: i64) -> (String, String) {
    let dt = Local
        .timestamp_opt(ts, 0)
        .single()
        .unwrap_or_else(Local::now);
    (
        dt.format("%Y-%m-%d").to_string(),
        dt.format("%H:%M").to_string(),
    )
}

/// Format a Unix timestamp into human display `DD/MM/YYYY HH:MM` in the local timezone.
pub fn format_scheduled_display(ts: i64) -> String {
    let dt = Local
        .timestamp_opt(ts, 0)
        .single()
        .unwrap_or_else(Local::now);
    dt.format("%d/%m/%Y %H:%M").to_string()
}

/// Format a localized relative countdown until `scheduled_at` relative to `now`.
pub fn format_countdown(scheduled_at: i64, now: i64, lang: Language) -> String {
    let diff = scheduled_at - now;
    if diff <= 0 {
        return match lang {
            Language::Vi => "Đến giờ gửi".to_string(),
            Language::En => "Due now".to_string(),
            Language::Ja => "送信時刻".to_string(),
        };
    }
    if diff < 60 {
        return match lang {
            Language::Vi => "Còn < 1 phút".to_string(),
            Language::En => "In < 1 min".to_string(),
            Language::Ja => "残り1分未満".to_string(),
        };
    }

    let days = diff / 86_400;
    let hours = (diff % 86_400) / 3_600;
    let mins = (diff % 3_600) / 60;

    if days > 0 {
        if hours > 0 {
            match lang {
                Language::Vi => format!("Còn {days} ngày {hours} giờ"),
                Language::En => format!("In {days}d {hours}h"),
                Language::Ja => format!("残り{days}日{hours}時間"),
            }
        } else {
            match lang {
                Language::Vi => format!("Còn {days} ngày"),
                Language::En => format!("In {days}d"),
                Language::Ja => format!("残り{days}日"),
            }
        }
    } else if hours > 0 {
        if mins > 0 {
            match lang {
                Language::Vi => format!("Còn {hours} giờ {mins} phút"),
                Language::En => format!("In {hours}h {mins}m"),
                Language::Ja => format!("残り{hours}時間{mins}分"),
            }
        } else {
            match lang {
                Language::Vi => format!("Còn {hours} giờ"),
                Language::En => format!("In {hours}h"),
                Language::Ja => format!("残り{hours}時間"),
            }
        }
    } else {
        match lang {
            Language::Vi => format!("Còn {mins} phút"),
            Language::En => format!("In {mins} min"),
            Language::Ja => format!("残り{mins}分"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Timelike;

    fn temp_test_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "thk_chat_sched_{tag}_{}_{}",
            std::process::id(),
            SCHEDULED_ID_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn save_and_load_reconciles_crashed_sending_and_overdue_pending() {
        let dir = temp_test_dir("reconcile");
        let now = 2_000_000_000i64;
        let items = vec![
            ScheduledMessage {
                id: "s1".into(),
                room_id: 10,
                room_name: "Team".into(),
                body: "Recent sending".into(),
                scheduled_at: now - 300, // 5 min ago -> recover to Pending
                created_at: now - 600,
                status: ScheduledMessageStatus::Sending,
            },
            ScheduledMessage {
                id: "s2".into(),
                room_id: 10,
                room_name: "Team".into(),
                body: "Old crashed sending".into(),
                scheduled_at: now - 1_200, // 20 min ago -> Missed
                created_at: now - 2_000,
                status: ScheduledMessageStatus::Sending,
            },
            ScheduledMessage {
                id: "s3".into(),
                room_id: 20,
                room_name: "Project".into(),
                body: "Overdue pending".into(),
                scheduled_at: now - 901, // >15 min overdue -> Missed
                created_at: now - 3_000,
                status: ScheduledMessageStatus::Pending,
            },
            ScheduledMessage {
                id: "s4".into(),
                room_id: 20,
                room_name: "Project".into(),
                body: "Future pending".into(),
                scheduled_at: now + 3_600,
                created_at: now,
                status: ScheduledMessageStatus::Pending,
            },
            ScheduledMessage {
                id: "s5".into(),
                room_id: 30,
                room_name: "Ops".into(),
                body: "Previously failed".into(),
                scheduled_at: now - 5_000,
                created_at: now - 6_000,
                status: ScheduledMessageStatus::Failed("network".into()),
            },
        ];

        save_scheduled_messages_in_dir(&dir, &items).unwrap();
        let loaded = load_scheduled_messages_in_dir_at(&dir, now);
        assert_eq!(loaded.len(), 5);
        assert_eq!(loaded[0].status, ScheduledMessageStatus::Pending);
        assert_eq!(loaded[1].status, ScheduledMessageStatus::Missed);
        assert_eq!(loaded[2].status, ScheduledMessageStatus::Missed);
        assert_eq!(loaded[3].status, ScheduledMessageStatus::Pending);
        assert_eq!(
            loaded[4].status,
            ScheduledMessageStatus::Failed("network".into())
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn date_time_parse_format_and_presets_work() {
        let ts = parse_local_date_time("2026-12-25", "09:30").unwrap();
        assert_eq!(
            format_local_date_time(ts),
            ("2026-12-25".to_string(), "09:30".to_string())
        );
        assert_eq!(format_scheduled_display(ts), "25/12/2026 09:30");

        assert!(parse_local_date_time("2026-99-01", "09:30").is_err());
        assert!(parse_local_date_time("2026-12-25", "25:00").is_err());

        let now = Local::now().timestamp();
        assert!(preset_in_minutes(15) >= now + 14 * 60);

        let tomorrow = Local.timestamp_opt(preset_tomorrow_9am(), 0).single().unwrap();
        assert_eq!(tomorrow.hour(), 9);
        assert_eq!(tomorrow.minute(), 0);
        assert_eq!(
            tomorrow.date_naive(),
            Local::now().date_naive() + Duration::days(1)
        );

        let next_mon = Local
            .timestamp_opt(preset_next_monday_9am(), 0)
            .single()
            .unwrap();
        assert_eq!(next_mon.weekday(), chrono::Weekday::Mon);
        assert_eq!(next_mon.hour(), 9);
        assert_eq!(next_mon.minute(), 0);
        assert!(next_mon.date_naive() > Local::now().date_naive());

        let id1 = new_scheduled_id();
        let id2 = new_scheduled_id();
        assert_ne!(id1, id2);
    }

    #[test]
    fn formats_countdown_across_languages() {
        let now = 1_700_000_000i64;
        assert_eq!(format_countdown(now, now, Language::Vi), "Đến giờ gửi");
        assert_eq!(format_countdown(now - 5, now, Language::En), "Due now");
        assert_eq!(format_countdown(now + 30, now, Language::Ja), "残り1分未満");
        assert_eq!(
            format_countdown(now + 15 * 60, now, Language::Vi),
            "Còn 15 phút"
        );
        assert_eq!(
            format_countdown(now + 2 * 3600 + 30 * 60, now, Language::En),
            "In 2h 30m"
        );
        assert_eq!(
            format_countdown(now + 86_400 + 3 * 3600, now, Language::Vi),
            "Còn 1 ngày 3 giờ"
        );
        assert_eq!(
            format_countdown(now + 2 * 86_400, now, Language::Ja),
            "残り2日"
        );
    }
}
