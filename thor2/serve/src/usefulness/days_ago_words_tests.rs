#![cfg(test)]

use super::days_ago_words;

#[test]
fn says_today_yesterday_and_days_never_zero_days() {
    let now = 10 * 86400;
    assert_eq!(days_ago_words(now, now), "today");
    assert_eq!(days_ago_words(now, now - 3600), "today");
    assert_eq!(days_ago_words(now, now - 86400), "yesterday");
    assert_eq!(days_ago_words(now, now - 3 * 86400), "3 days ago");
    assert_eq!(days_ago_words(now, now + 500), "today", "a clock slip never reads as a negative age");
}
