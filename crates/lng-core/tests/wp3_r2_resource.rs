use lng_core::{context::analyze_context, Session};

#[test]
fn postcommit_prior_matches_full_projection_at_every_observation() {
    for n in [0, 199, 200, 201, 202, 401] {
        let mut doc = "я".repeat(n);
        let mut session = Session::default();
        let mut reference = 0.0f32;
        for word in [
            "?",
            "Alex",
            "alex",
            "Alex",
            "привет",
            "‘Kato’s’",
            "gjcnfhf.cm",
            "read",
            "some",
            "more",
            "small",
            "words",
            "in",
            "this",
            "line",
            "and",
            "then",
            "start",
            "again!",
            "ёж",
            "ё",
            "Қазақ",
            "123",
            "…",
        ] {
            let start = doc.char_indices().rev().nth(200).map_or(0, |(n, _)| n);
            let info = analyze_context(&format!("{}{word} ", &doc[start..]));
            if info.confidence > 0.2 {
                reference = (reference * 0.55 + info.bias * 0.45).clamp(-1.0, 1.0);
            } else {
                reference *= 0.9;
            }
            session.observe(&doc, word);
            assert_eq!(session.prior().to_bits(), reference.to_bits());
            doc.push_str(word);
            doc.push(' ');
        }
    }
}
