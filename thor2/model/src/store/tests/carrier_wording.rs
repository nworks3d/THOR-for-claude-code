use super::*;

#[test]
fn carriers_in_words_names_the_count_and_only_the_last_three_past_three() {
    let carrier = |n: usize| Carrier {
        session: format!("s{n}"),
        agent: None,
        filed_at: "2026-09-01T10:00:00Z".to_string(),
        report: format!("eval-{n}"),
    };
    let all: Vec<Carrier> = (1..=127).map(carrier).collect();
    assert_eq!(carriers_in_words(&all[..3]), "session s1 on 2026-09-01, s2 on 2026-09-01, s3 on 2026-09-01");
    let words = carriers_in_words(&all);
    assert_eq!(words, "127 valid evaluation(s), the last 3: session s125 on 2026-09-01, s126 on 2026-09-01, s127 on 2026-09-01");
    assert!(words.len() < 200 && !words.contains("s124"), "{words}");
}
