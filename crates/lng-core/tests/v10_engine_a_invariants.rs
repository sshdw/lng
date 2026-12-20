//! Engine A v10 invariants: structured decision API, context/guard features,
//! bounded typo search, short-word context recall, case/punctuation/suffix
//! preservation, mixed-language safety, and regression protections.

use lng_core::context::analyze_context;
use lng_core::{
    correction_context, decide_context, decide_prefix, decide_with_context, tables, Action,
    Direction, Lang, Session, Trigger,
};

fn assert_keep(token: &str, dir: Direction, ctx: &str, prior: f32) {
    let d = decide_context(token, dir, ctx, prior);
    assert_eq!(d.action, Action::Keep, "{token} {ctx:?} reason={}", d.reason);
    assert_eq!(d.output, token, "{token} {ctx:?}");
    assert_eq!(d.trigger, Trigger::Boundary);
    assert!((0.0..=1.0).contains(&d.confidence));
}

fn assert_replace(token: &str, dir: Direction, ctx: &str, want: &str) {
    let d = decide_context(token, dir, ctx, 0.0);
    assert_eq!(
        d.action,
        Action::Replace,
        "{token} {ctx:?} got keep reason={}",
        d.reason
    );
    assert_eq!(d.output, want, "{token} {ctx:?} reason={}", d.reason);
    assert_eq!(d.trigger, Trigger::Boundary);
    assert!((0.0..=1.0).contains(&d.confidence));
    assert_eq!(
        correction_context(token, dir, ctx, 0.0).as_deref(),
        Some(want),
        "legacy adapter diverged for {token} {ctx:?}"
    );
}

#[test]
fn decision_api_is_authoritative_and_prefix_probe_never_replaces() {
    let d = decide_context("ghbdtn", Direction::ToRu, "Я хочу сказать ", 0.0);
    assert_eq!(d.action, Action::Replace);
    assert_eq!(d.output, "привет");
    assert_eq!(d.trigger, Trigger::Boundary);
    assert!(d.confidence > 0.5 && d.confidence <= 1.0);
    assert!(!d.reason.is_empty());
    assert_eq!(d.features.length, 6);
    assert_eq!(d.features.source, lng_core::Lang::En);
    assert_eq!(d.features.target, lng_core::Lang::Ru);
    assert!(d.features.margin > 0.0);
    assert!(!d.features.typo_corrected);

    let kept = decide_context("ghbdtn", Direction::ToRu, "I typed ", 0.0);
    assert_eq!(kept.action, Action::Keep);
    assert_eq!(kept.output, "ghbdtn");
    assert_eq!(kept.trigger, Trigger::Boundary);
    assert!((0.0..=1.0).contains(&kept.confidence));
    assert_eq!(kept.reason, "guard_meta_language_context");

    // Prefix probes are informational and never replace, even for a complete
    // token string supplied by a caller while the caret is mid-token.
    for token in ["ghbdt", "ghbdtn", "рш", "cfg", "рудд"] {
        for dir in [Direction::ToRu, Direction::ToEn] {
            let d = decide_prefix(token, dir, "Я хочу сказать ", 0.0);
            assert_eq!(d.action, Action::Keep, "{token} {dir:?}");
            assert_eq!(d.output, token);
            assert_eq!(d.trigger, Trigger::PrefixProbe);
            assert_eq!(d.reason, "prefix_probe_incomplete_token");
            assert!((0.0..=1.0).contains(&d.confidence));
        }
    }

    // Existing helpers route through the same guards/evaluation: token-level
    // guards and structural context guards are no longer bypassed.
    let ru = analyze_context("Я хочу сказать ");
    assert_eq!(
        decide_with_context("ghbdtn", Direction::ToRu, &ru, 0.0).as_deref(),
        Some("привет")
    );
    assert_eq!(decide_with_context("jq", Direction::ToRu, &ru, 0.0), None);
    assert_eq!(
        decide_with_context("ghbdtn_var", Direction::ToRu, &ru, 0.0),
        None
    );
    let const_ctx = analyze_context("const ");
    assert_eq!(
        decide_with_context("ghbdtn", Direction::ToRu, &const_ctx, 0.0),
        None
    );
    let en = analyze_context("She said ");
    assert_eq!(
        decide_with_context("ауыл", Direction::ToEn, &en, 0.0),
        None
    );
    assert_eq!(
        decide_with_context("руддщ", Direction::ToEn, &analyze_context("const "), 0.0),
        None
    );
    assert_eq!(decide_with_context("ghbdtn", Direction::ToRu, &analyze_context(""), 0.0).as_deref(), Some("привет"));
}

#[test]
fn cfg_casual_russian_vs_config_code_domain() {
    for (ctx, want) in [
        ("Привет, ", "сап"),
        ("О, ", "сап"),
        ("Слушай, ", "сап"),
        ("Привет — ", "сап"),
        ("Привет... ", "сап"),
        ("Ну, ", "сап"),
        ("Да, ", "сап"),
        ("Ок, ", "сап"),
        ("Спасибо, ", "сап"),
        ("Хорошо, ", "сап"),
    ] {
        assert_replace("cfg", Direction::ToRu, ctx, want);
    }
    assert_replace("cfg!", Direction::ToRu, "Привет, ", "сап!");
    assert_replace("cfg,", Direction::ToRu, "Привет, ", "сап,");
    // Capitalized short forms are not casual lowercase slang.
    assert_keep("Cfg", Direction::ToRu, "Привет, ", 0.0);

    for ctx in [
        "Use ",
        "Поправь ",
        "Открой ",
        "Поправь, ",
        "Открой, ",
        "Проверь! ",
        "Сохрани... ",
        "Сделай — ",
        "Я обновил, ",
        "Мы исправили? ",
        "Просто поправь, ",
        "We use ",
        "В файле укажи ",
        "Проверь параметр ",
        "Привет, в файле ",
        "const ",
        "docker run -- ",
        "The parser reads the ",
        ", ",
        "— ",
        "... ",
        "",
    ] {
        assert_keep("cfg", Direction::ToRu, ctx, 0.0);
    }
    assert_keep("cfg,", Direction::ToRu, "Поправь ", 0.0);
    assert_keep("cfg", Direction::ToRu, "", 0.0);
    assert_keep("Cfg", Direction::ToRu, "", 0.0);
    assert_keep("Cfg", Direction::ToRu, "Привет, ", 0.0);
    // Productive casual/greeting contexts generalize via lexical stems;
    // technical contexts still stay blocked.
    for ctx in [
        "Здарова, ",
        "Йоу, ",
        "Как дела, ",
        "Чувак, ",
        "Бро, ",
        "Приветик, ",
        "Окей, ",
        "Здорово, ",
    ] {
        assert_replace("cfg", Direction::ToRu, ctx, "сап");
    }
    for ctx in [
        "Здарова, в файле ",
        "Чувак, конфиг ",
        "Окей, параметр ",
        "Привет, токен ",
    ] {
        assert_keep("cfg", Direction::ToRu, ctx, 0.0);
    }
    for token in [
        "CFG",
        "config.cfg",
        "cfgLoader",
        "--cfg",
        "CFG_PATH",
        "cfg=1",
        "cfg1",
    ] {
        assert_keep(token, Direction::ToRu, "Привет, ", 0.0);
        assert_keep(token, Direction::ToRu, "", 0.0);
    }
}

#[test]
fn short_context_words_recall_and_isolated_ambiguity() {
    // ye / Ye including previous-sentence Russian evidence and case.
    assert_replace("ye", Direction::ToRu, "Ладно, ", "ну");
    assert_replace("ye", Direction::ToRu, "Он сказал: ", "ну");
    assert_replace("ye?", Direction::ToRu, "Ладно, ", "ну?");
    assert_replace("Ye", Direction::ToRu, "Ладно, ", "Ну");
    assert_replace("Ye", Direction::ToRu, "Привет! ", "Ну");
    assert_keep("ye", Direction::ToRu, "They sell ", 0.0);
    assert_keep("Ye", Direction::ToRu, "We saw ", 0.0);
    assert_keep("Ye", Direction::ToRu, "The artist ", 0.0);
    assert_keep("ye", Direction::ToRu, "const ", 0.0);
    assert_keep("ye", Direction::ToRu, "", 0.0);
    assert_keep("YE", Direction::ToRu, "The sign said ", 0.0);
    assert_keep("ye", Direction::ToRu, "I know. ", 0.0);

    // Apostrophe-key 'n -> эт in strong Russian context, guarded elsewhere.
    for (token, ctx, want) in [
        ("'n", "Ну ", "эт"),
        ("'n", "Слушай, ну ", "эт"),
        ("'n", "Это ", "эт"),
        ("'n!", "Ну ", "эт!"),
    ] {
        assert_replace(token, Direction::ToRu, ctx, want);
    }
    for (token, ctx) in [
        ("'n", "Rock "),
        ("'n", "Он написал « "),
        ("'n", "Он сказал: \""),
        ("'n", "const quote = "),
        ("'n", "let s = \""),
        ("'n", "Use "),
        ("'n", ""),
    ] {
        assert_keep(token, Direction::ToRu, ctx, 0.0);
    }

    // Bracket/per-letter slang keys.
    for (token, ctx, want) in [
        ("[p", "Ну ", "хз"),
        ("[p", "Да ", "хз"),
        ("[p", "Ну и ", "хз"),
        ("[p?", "Ну ", "хз?"),
        ("g;", "Ну ", "пж"),
        ("v,", "Ну ", "мб"),
    ] {
        assert_replace(token, Direction::ToRu, ctx, want);
    }
    // Unknown two-letter targets are rejected by the exact-target rule; once
    // the data workstream adds these slang entries to the lexicon the exact
    // target path must convert them without any token-specific engine branch.
    for (token, ctx, target) in [(",k", "Ну ", "бл"), ("xl", "Ну ", "чд")] {
        if tables::lexicon(Lang::Ru).lookup(target).is_some() {
            assert_replace(token, Direction::ToRu, ctx, target);
        } else {
            assert_keep(token, Direction::ToRu, ctx, 0.0);
        }
    }
    for (token, ctx) in [
        ("[p", "$ echo "),
        ("[p", "Use "),
        ("[p", "const a = "),
        ("[p", "Открой https://example.com/ "),
        ("[p", "Он написал « "),
        ("[p", ""),
        ("g;", "for ( "),
        ("v,", "foo("),
        (",k", "Use "),
        ("xl", "Buy size "),
    ] {
        assert_keep(token, Direction::ToRu, ctx, 0.0);
    }

    // jr case-preserving in Russian context.
    assert_replace("jr", Direction::ToRu, "Ладно, ", "ок");
    assert_replace("jr", Direction::ToRu, "Он ответил: ", "ок");
    assert_replace("jr", Direction::ToRu, "Ну ", "ок");
    assert_replace("jr!", Direction::ToRu, "Ладно, ", "ок!");
    assert_replace("Jr", Direction::ToRu, "Ладно, ", "Ок");
    for (token, ctx) in [
        ("Jr", "John Smith "),
        ("jr", "Sammy "),
        ("jr", "I run "),
        ("jr", "const "),
        ("jr_dev", "Ладно, "),
        ("john_jr", "I met "),
    ] {
        assert_keep(token, Direction::ToRu, ctx, 0.0);
    }
    // in-context short ToEn recall; isolated ambiguity abstains.
    assert_replace("ак", Direction::ToEn, "He nodded: ", "fr");
    assert_keep("ак", Direction::ToEn, "Он сказал ", 0.0);
    assert_keep("ак", Direction::ToEn, "", 0.0);
    assert_keep("рш", Direction::ToEn, "В русском тексте буквы ", 0.0);
    assert_keep("рш", Direction::ToEn, "", 0.0);
    assert_keep("рш", Direction::ToEn, "Он сказал ", 0.0);
    assert_replace("рш", Direction::ToEn, "She smiled and said ", "hi");
    assert_replace("рш!", Direction::ToEn, "She said ", "hi!");

    // Single letters require positive target-language context; isolated and
    // opposing-language contexts abstain.
    for (token, ctx, want) in [
        ("d", "Я хочу сказать ", "в"),
        ("z", "Я хочу сказать ", "я"),
        ("f", "Я хочу сказать ", "а"),
    ] {
        assert_replace(token, Direction::ToRu, ctx, want);
    }
    for token in ["d", "z", "f"] {
        assert_keep(token, Direction::ToRu, "", 0.0);
        assert_keep(token, Direction::ToRu, "I like ", 0.0);
    }
    assert_replace("Z", Direction::ToRu, "Я хочу пить. ", "Я");
    assert_keep("Z", Direction::ToRu, "I know. ", 0.0);
}

#[test]
fn bounded_typo_search_positives_negatives_and_guards() {
    for (token, dir, ctx, want) in [
        ("ghvdtn", Direction::ToRu, "Я хотел написать ", "привет"),
        ("ghvdtn", Direction::ToRu, "Он опять набрал ", "привет"),
        ("Ghvdtn", Direction::ToRu, "Я хотел написать ", "Привет"),
        ("ghvdtn!", Direction::ToRu, "Я хотел написать ", "привет!"),
        ("GHVDTN", Direction::ToRu, "Я хотел написать ", "ПРИВЕТ"),
        ("ghbdtm", Direction::ToRu, "Я хотел написать ", "привет"),
        ("Ghbdtm", Direction::ToRu, "Я хотел написать ", "Привет"),
        ("ghbdtm", Direction::ToRu, "Он сказал: \"", "привет"),
        ("ghbdnt", Direction::ToRu, "Я хотел написать ", "привет"),
        ("ghbdttn", Direction::ToRu, "Я хотел написать ", "привет"),
        ("ghbtn", Direction::ToRu, "Я хотел написать ", "привет"),
        ("ghbdn", Direction::ToRu, "Я хотел написать ", "привет"),
        ("ghbdtnn", Direction::ToRu, "Он написал ", "привет"),
        // Punct-key target letters and plausible transposition/substitution.
        ("cgfqb,j", Direction::ToRu, "Я хочу сказать ", "спасибо"),
        ("[jhij", Direction::ToRu, "Я хочу сказать ", "хорошо"),
        ("hf,jftn", Direction::ToRu, "Я хочу сказать ", "работает"),
        ("rjvg.nth", Direction::ToRu, "Я хочу сказать ", "компьютер"),
        ("ghbtdn", Direction::ToRu, "Я хочу сказать ", "привет"),
        ("ghbtdn", Direction::ToRu, "Он сказал ", "привет"),
        ("рудщ", Direction::ToEn, "She said ", "hello"),
        ("Рудщ", Direction::ToEn, "She said ", "Hello"),
        ("рудщ!", Direction::ToEn, "She said ", "hello!"),
        ("ерфлы", Direction::ToEn, "She said ", "thanks"),
        ("ерфлы!", Direction::ToEn, "She said ", "thanks!"),
    ] {
        let d = decide_context(token, dir, ctx, 0.0);
        assert_eq!(d.action, Action::Replace, "{token} {dir:?}");
        assert_eq!(d.output, want, "{token} {dir:?} reason={}", d.reason);
        assert!(d.features.typo_corrected, "{token}");
        assert!(d.reason.starts_with("typo_"));
    }

    // Weak/neutral/empty context must not hallucinate a typo correction to
    // the common word; literal layout conversion or abstain is acceptable.
    for ctx in ["О, ", "", "123 ", "I typed ", "const "] {
        let out = correction_context("ghvdtn", Direction::ToRu, ctx, 0.0);
        assert_ne!(out.as_deref(), Some("привет"), "ctx={ctx:?}");
    }
    for ctx in ["I typed ", "const "] {
        assert_eq!(
            correction_context("ghbdtm", Direction::ToRu, ctx, 0.0),
            None
        );
        assert_eq!(
            correction_context("ерфлы", Direction::ToEn, ctx, 0.0),
            None
        );
        assert_eq!(
            correction_context("ghbtdn", Direction::ToRu, ctx, 0.0),
            None
        );
    }
    // Malformed punctuation keys are not typo-repaired; valid rare literal
    // inflections are not turned into common words by punct-key insertion.
    assert_keep("ghb'dtn", Direction::ToRu, "Я хочу сказать ", 0.0);
    let vt_ctx = correction_context("vt;e", Direction::ToRu, "Хребтом разногласий ", 0.0);
    assert_ne!(vt_ctx.as_deref(), Some("между"));
    assert!(vt_ctx.is_none() || vt_ctx.as_deref() == Some("межу"));

    // Caret-truncated / partial prefixes abstain instead of emitting a stem
    // or completing the word at the boundary.
    assert_keep("ghbdt", Direction::ToRu, "Я хотел написать ", 0.0);
    assert_keep("рудд", Direction::ToEn, "She wanted to say ", 0.0);

    // Same-layout typos, names, slang and elongations are never "fixed".
    for (token, dir, ctx) in [
        ("превет", Direction::ToEn, "Я хотел написать "),
        ("привееет", Direction::ToEn, "Я хотел написать "),
        ("приветт", Direction::ToEn, "Он сказал "),
        ("пиривет", Direction::ToEn, "Он сказал "),
        ("teh", Direction::ToRu, "I saw "),
        ("recieve", Direction::ToRu, "I will "),
        ("hahaha", Direction::ToRu, "She wrote "),
        ("yessss", Direction::ToRu, "He said "),
        ("broooo", Direction::ToRu, "My friend said "),
        ("Джон", Direction::ToEn, "Вчера "),
        ("Иван", Direction::ToEn, "Вчера "),
        ("John", Direction::ToRu, "Вчера "),
        ("Apple", Direction::ToRu, "Вчера "),
        ("yeet", Direction::ToRu, "He will "),
        ("кринж", Direction::ToEn, "Это "),
        ("лол", Direction::ToEn, "Ну ты "),
        ("го", Direction::ToEn, "Ну что, "),
        ("имба", Direction::ToEn, "Это "),
        ("краш", Direction::ToEn, "Мой "),
        ("рофл", Direction::ToEn, "Ну ты "),
    ] {
        assert_eq!(
            correction_context(token, dir, ctx, 0.0),
            None,
            "{token} {dir:?}"
        );
    }
    // Proper names / rare words one substitution away from a common word are
    // not silently rewritten by typo search.
    assert_eq!(
        correction_context("Фтнф", Direction::ToEn, "We discussed ", 0.0).as_deref(),
        Some("Anya")
    );
    assert_ne!(
        correction_context("ыукву", Direction::ToEn, "We discussed ", 0.0).as_deref(),
        Some("serve")
    );
    assert_ne!(
        correction_context("vble", Direction::ToRu, "он опять заруинил катку на ", 0.0)
            .as_deref(),
        Some("виду")
    );
    assert_eq!(
        correction_context("rtlh", Direction::ToRu, "Мы обсудили ", 0.0).as_deref(),
        Some("кедр")
    );
    assert_eq!(
        correction_context("gkfnj?", Direction::ToRu, "Какова высота этого ", 0.0).as_deref(),
        Some("плато?")
    );
    // Expressive wrong-layout elongation is preserved, not collapsed.
    assert_eq!(
        correction_context("ghbdtttn", Direction::ToRu, "", 0.0).as_deref(),
        Some("привееет")
    );
}

#[test]
fn code_shell_config_meta_url_quotes_guards() {
    for ctx in [
        "$ ",
        "> ",
        "% ",
        "# ",
        "PS> ",
        "C:\\> ",
        "user@host:~$ ",
        "[user@host dir]$ ",
        ">>> ",
        "λ ",
        "const ",
        "export const ",
        "function ",
        "git ",
        "sudo ",
        "echo ",
        "def ",
        "import ",
        "SELECT * FROM ",
        "{\"key\": \"",
        "token=",
        "api_key=",
        "https://example.com/",
        "C:\\Users\\",
        "Мы запустили ssh ",
        "Мы запустили cat ",
        "В терминале набери ",
        "В терминале cat ",
        "The wrong-layout string ",
        "I typed ",
    ] {
        assert_keep("ghbdtn", Direction::ToRu, ctx, 0.0);
    }
    for ctx in ["const ", "print(\"", "api_key=", "password=", "https://example.com/", "C:\\Users\\"] {
        assert_keep("руддщ", Direction::ToEn, ctx, 0.0);
    }
    assert_keep("руддщ", Direction::ToEn, "В тексте слово ", 0.0);
    assert_keep("дщд", Direction::ToEn, "print(\"", 0.0);
    assert_keep("рш", Direction::ToEn, "const ", 0.0);
    assert_keep("cfg", Direction::ToRu, "const ", 0.0);
    assert_keep("cfg", Direction::ToRu, "В файле укажи ", 0.0);
    assert_keep("cfg", Direction::ToRu, "Проверь параметр ", 0.0);
    assert_keep("ghbdtn", Direction::ToRu, "api_key=", 0.0);
    assert_keep("ghbdtn", Direction::ToRu, "token=", 0.0);

    // Non-code prose with currency/comment-like slashes still corrects.
    assert_replace("ghbdtn", Direction::ToRu, "Цена $5 и ", "привет");
    assert_replace("ghbdtn", Direction::ToRu, "The price is $5 and ", "привет");
    assert_replace("ghbdtn", Direction::ToRu, "// ", "привет");
    // Quoted prose converts except short punctuation-key literals.
    for ctx in ["Он сказал: \"", "Он написал «", "Он произнёс: '", "Он сказал (", "She wrote \""] {
        assert_replace("ghbdtn", Direction::ToRu, ctx, "привет");
    }
    // Previous-sentence Russian fallback works; English fallback contradicts.
    assert_replace("ghbdtn", Direction::ToRu, "Он ушёл. ", "привет");
    assert_replace("ghbdtn", Direction::ToRu, "Привет! ", "привет");
    assert_keep("ghbdtn", Direction::ToRu, "I went home. ", 0.0);
    // Local command scope: a launch/script cue earlier in the sentence does
    // not block prose after intervening reporting words, while terminal/
    // command-entry cues stay authoritative.
    assert_replace("ghbdtn", Direction::ToRu, "Я запустил скрипт и сказал ", "привет");
    assert_keep("ghbdtn", Direction::ToRu, "Мы запустили ssh ", 0.0);
    assert_keep("ghbdtn", Direction::ToRu, "Мы запустили cat ", 0.0);
    assert_keep(
        "ghbdtn",
        Direction::ToRu,
        "В терминале введи команду cat файл ",
        0.0,
    );
    // `ofc` is a common known source collision with strong current Russian
    // evidence and a common exact target; it must not be over-protected.
    assert_replace("ofc", Direction::ToRu, "я ", "щас");
    assert_keep("ок", Direction::ToEn, "She said ", 0.0);
    // Russian dialogue inside quotes converts; literal short punctuation-key
    // tokens immediately at an opening quote stay protected.
    assert_replace("[p", Direction::ToRu, "Он сказал: « Ну ", "хз");
    assert_keep("[p", Direction::ToRu, "Он написал « ", 0.0);
    assert_keep("'n", Direction::ToRu, "Он написал « ", 0.0);
}

#[test]
fn mixed_language_and_surrounding_valid_tokens_untouched() {
    for (token, dir, ctx) in [
        ("push", Direction::ToRu, "я сегодня "),
        ("release", Direction::ToRu, "я сегодня push сделал в main и обновил "),
        ("deploy", Direction::ToRu, "Мы обсудили "),
        ("Docker", Direction::ToRu, "Мы используем "),
        ("Kubernetes", Direction::ToRu, "Мы используем Docker и "),
        ("API", Direction::ToRu, "Проверь "),
        ("pull", Direction::ToRu, "Он открыл "),
        ("request", Direction::ToRu, "Он открыл pull "),
        ("review", Direction::ToRu, "Я жду "),
        ("fix", Direction::ToRu, "Он запушил "),
        ("bug", Direction::ToRu, "Нашёл "),
        ("commit", Direction::ToRu, "Сделай "),
        ("ghbdtn", Direction::ToRu, "Я хотел сказать "),
        ("привет", Direction::ToEn, "I said "),
        ("hello", Direction::ToEn, "Он написал "),
        ("gitignore_demo", Direction::ToRu, "Открой "),
    ] {
        if token == "ghbdtn" {
            assert_replace(token, dir, ctx, "привет");
        } else {
            assert_keep(token, dir, ctx, 0.0);
        }
    }
    assert_replace("ghbdtn", Direction::ToRu, "я сегодня push сделал и ", "привет");
    assert_replace("cltkfk", Direction::ToRu, "я сегодня push ", "сделал");
    assert_replace("вуздщн", Direction::ToEn, "I will ", "deploy");
    assert_replace(
        "лгиуктуеуы",
        Direction::ToEn,
        "We use Docker and ",
        "kubernetes",
    );
    assert_replace("ujnjd,", Direction::ToRu, "The report is ", "готов,");
    assert_replace("yjdsq", Direction::ToRu, "The client liked our ", "новый");
}

#[test]
fn case_punctuation_suffix_separators_and_key_guards() {
    for (token, dir, ctx, want) in [
        ("ghbdtn", Direction::ToRu, "", "привет"),
        ("Ghbdtn", Direction::ToRu, "", "Привет"),
        ("GHBDTN", Direction::ToRu, "", "ПРИВЕТ"),
        ("ghbdtn!", Direction::ToRu, "", "привет!"),
        ("Ghbdtn!?", Direction::ToRu, "", "Привет!?"),
        ("ghbdtn...", Direction::ToRu, "", "привет..."),
        ("ghbdtn,", Direction::ToRu, "", "привет,"),
        ("ghbdtn?", Direction::ToRu, "", "привет?"),
        ("ghbdtn…", Direction::ToRu, "", "привет…"),
        ("ghbdtn—", Direction::ToRu, "", "привет—"),
        ("рш", Direction::ToEn, "She said ", "hi"),
        ("Рш", Direction::ToEn, "She said ", "Hi"),
        ("рш!", Direction::ToEn, "She said ", "hi!"),
        ("руддщ", Direction::ToEn, "She said ", "hello"),
        ("Руддщ", Direction::ToEn, "She said ", "Hello"),
        ("РУДДЩ", Direction::ToEn, "She said ", "HELLO"),
        ("руддщ!", Direction::ToEn, "She said ", "hello!"),
        ("руддщ...", Direction::ToEn, "She said ", "hello..."),
        ("ye", Direction::ToRu, "Ладно — ", "ну"),
        ("t`", Direction::ToRu, "Я знаю ", "её"),
        ("to`", Direction::ToRu, "", "ещё"),
        ("TO~", Direction::ToRu, "", "ЕЩЁ"),
        ("[jhjij", Direction::ToRu, "Всё будет ", "хорошо"),
        ("k.,k.", Direction::ToRu, "", "люблю"),
    ] {
        assert_replace(token, dir, ctx, want);
    }

    // Isolated exact known targets are allowed when the Cyrillic source is
    // implausible and the layout margin/evidence is strong; short ambiguous
    // tokens still abstain.
    assert_replace("руддщ", Direction::ToEn, "", "hello");
    assert_replace("руддщ...", Direction::ToEn, "", "hello...");
    assert_replace("руддщ!", Direction::ToEn, "", "hello!");
    assert_replace("руддщ?", Direction::ToEn, "", "hello?");
    assert_replace("фдерщ", Direction::ToEn, "", "altho");
    assert_keep("рш", Direction::ToEn, "", 0.0);
    assert_keep("ye", Direction::ToRu, "", 0.0);
    assert_keep("'n", Direction::ToRu, "", 0.0);
    assert_keep("[p", Direction::ToRu, "", 0.0);
    assert_keep("jr", Direction::ToRu, "", 0.0);

    // Punctuation-key corruptions and identifiers remain untouched.
    for token in [
        "[ghbdtn]",
        "ghbdtn;",
        "'ghbdtn",
        "`ghbdtn",
        "\"ghbdtn",
        "ghbdtn]",
        "ghbdtn`",
        "ghbdtn.eu",
        "ghbdtn.sql",
        "ghbdtn.ru",
        "ghbdtn.com",
        "ghbdtn_var",
        "ghbdtn2",
        "ghbdtn-test",
        "ghbdtn@example.com",
        "src/ghbdtn.rs",
        "cfg=1",
        "E=mc2",
        "ghbdtn^2",
        "((ghbdtn))",
        "\"'ghbdtn",
        "c]",
        "d]",
        "c`",
        "A.",
    ] {
        assert_keep(token, Direction::ToRu, "Я хочу сказать ", 0.0);
    }
    assert_keep("c!", Direction::ToRu, "", 0.0);
    for token in ["ghbdtn.eu", "ghbdtn.sql", "ghbdtn.com", "user.name", "foo,bar"] {
        assert_keep(token, Direction::ToRu, "", 0.0);
    }
    // Protected identifiers / abbreviations and kazakh/translit guards.
    for token in [
        "jq", "yq", "ci", "cd", "csv", "tsv", "eof", "eol", "crlf", "rg", "fd", "gh",
        "kubectl", "helm", "terraform", "ansible", "tmux", "htop", "curl", "wget",
        "grep", "sed", "awk", "sudo", "apt", "brew", "winget", "choco", "pip", "npm",
        "pnpm", "yarn", "bun", "deno", "node", "nodejs", "rustc", "cargo", "gcc",
        "clang", "cmake", "ninja", "make", "bash", "zsh", "pwsh", "powershell", "vim",
        "nvim", "emacs", "code", "git", "docker", "podman", "nginx", "apache",
        "systemctl", "journalctl", "uname", "whoami", "printenv", "chmod", "chown",
        "mkdir", "rmdir", "rsync", "scp", "vscode", "jetbrains", "intellij", "pycharm",
        "webstorm", "github", "gitlab", "bitbucket", "openai", "chatgpt", "codex",
        "discord", "telegram", "supabase", "firebase", "vercel", "netlify",
        "cloudflare", "postgres", "postgresql", "mysql", "sqlite", "mongodb", "redis",
        "json", "yaml", "toml", "xml", "html", "css", "scss", "sql", "http", "https",
        "api", "sdk", "cli", "gui", "ide", "url", "uri", "ssh", "tls", "ssl", "jwt",
        "utf8", "ascii", "unicode", "readme", "Json", "JSON", "CSV", "EOF", "QXZ",
    ] {
        assert_keep(token, Direction::ToRu, "", 0.0);
    }
    for token in [
        "ОГРН", "ТУ", "ОГЭ", "ПК", "ПО", "ндфл", "Ндфл", "НДФЛ", "рсфср", "сср",
        "фз", "гк", "ук", "мгу", "мфц", "ндс", "НДС", "вуз", "Вуз", "егэ", "огэ",
        "гиа", "инн", "снилс", "ооо", "мчс", "мвд", "фсб", "ржд", "вшэ", "мфти",
        "мифи", "спбгу", "кфу", "гибдд", "ПП", "рф", "Рф", "ауыл", "туыс",
        "сәлем", "қазақ", "рахмет",
    ] {
        assert_keep(token, Direction::ToEn, "The docs mention ", 0.0);
        assert_keep(token, Direction::ToEn, "", 0.0);
    }
    for ctx in ["", "Они, ", "Я думаю, что "] {
        assert_keep("Иуде", Direction::ToEn, ctx, 0.0);
    }
    for word in [
        "privet", "kak", "dela", "spasibo", "horosho", "poka", "lyublyu", "net", "da",
    ] {
        assert_keep(word, Direction::ToRu, "Я хочу сказать ", 0.0);
    }
    assert_replace("yf", Direction::ToRu, "Я хочу сказать ", "на");
    assert_keep("ghbdtn", Direction::ToRu, "Бұл сөз ", 0.0);
    assert_eq!(correction_context("Jq,", Direction::ToRu, "", 0.0).as_deref(), Some("Ой,"));
}

#[test]
fn two_letter_mappings_are_exact_plausible_and_bounded() {
    // Reviewer counterexamples: unknown/nonword two-letter targets rejected.
    // `xl`/`,k` positivity is tested conditionally above: their targets are
    // exact lexicon slang only after the data-tables merge.
    for token in [
        "md", "js", "ts", "ml", "ip", "os", "ww", "yy", "gi", ";j", ",n", ";k", ".y",
        ".n", ";n",
    ] {
        assert_keep(token, Direction::ToRu, "Ну ", 0.0);
    }
    // Leading sentence-dot key is allowed for a common target with sentence
    // punctuation (`.u.` -> `юг.`), but not a rare/nonword target (`.y`).
    assert_replace(".u.", Direction::ToRu, "Зимой птицы улетают на ", "юг.");
    // Short suffix sentence punctuation after a key core still works.
    assert_replace("t.", Direction::ToRu, "Он позвал ", "ею");
    assert_replace("cnsl", Direction::ToRu, "Где страх, там и ", "стыд");
    // Legitimate exact two-letter mappings stay.
    for (token, ctx, want) in [
        ("ye", "Ладно, ", "ну"),
        ("yt", "Я хочу сказать ", "не"),
        ("yf", "Я хочу сказать ", "на"),
        ("jr", "Ладно, ", "ок"),
        ("'n", "Ну ", "эт"),
        ("[p", "Ну ", "хз"),
    ] {
        assert_replace(token, Direction::ToRu, ctx, want);
    }
    // Exhaustive lowercase two-letter probe: flips are bounded and every
    // emitted target is an exact Russian lexicon word with a valid initial.
    let mut flips = 0usize;
    for a in b'a'..=b'z' {
        for b in b'a'..=b'z' {
            let tok = format!("{}{}", a as char, b as char);
            if let Some(out) = correction_context(&tok, Direction::ToRu, "Ну ", 0.0) {
                flips += 1;
                let mapped = lng_core::layout::map_core(&tok, Direction::ToRu).unwrap().alt;
                let analysis = lng_core::score::analyze(lng_core::Lang::Ru, &mapped);
                assert!(analysis.known && analysis.exact, "{tok}->{out} nonlexical");
                assert!(
                    !matches!(mapped.chars().next(), Some('ь' | 'ы' | 'ъ')),
                    "{tok}->{out} impossible initial"
                );
                assert!(analysis.score >= -6.4, "{tok}->{out} too rare");
            }
        }
    }
    assert!(flips <= 140, "too many two-letter flips: {flips}");

    // `ок` is a valid Russian slang word; do not flip it to rare `jr` in
    // English context. Valid short ToEn positives remain, including lower
    // frequency exact targets with strong target context and implausible source.
    assert_keep("ок", Direction::ToEn, "She said ", 0.0);
    assert_keep("ок", Direction::ToEn, "", 0.0);
    assert_keep("ок", Direction::ToEn, "I know. ", 0.0);
    assert_replace("ак", Direction::ToEn, "He nodded: ", "fr");
    assert_replace("пп", Direction::ToEn, "She wrote ", "gg");
    assert_replace("ем", Direction::ToEn, "I watch ", "tv");
    assert_replace("рз", Direction::ToEn, "this boss has way too much ", "hp");
    assert_replace("уя", Direction::ToEn, "gg ", "ez");
}

#[test]
fn short_punctuation_runs_never_emit_partial_suffix_garbage() {
    for token in ["v,,,", "v,,", "v,", "'n!", "[p?", "t`", "to`"] {
        let out = correction_context(token, Direction::ToRu, "Ну ", 0.0);
        if let Some(ref value) = out {
            assert!(!value.contains(",,,"), "{token} -> {value}");
            assert!(!value.ends_with(",,"), "{token} -> {value}");
        }
    }
    assert_eq!(
        correction_context("v,", Direction::ToRu, "Ну ", 0.0).as_deref(),
        Some("мб")
    );
    assert_eq!(
        correction_context("'n!", Direction::ToRu, "Ну ", 0.0).as_deref(),
        Some("эт!")
    );
    assert_eq!(
        correction_context("[p?", Direction::ToRu, "Ну ", 0.0).as_deref(),
        Some("хз?")
    );
    let v3 = correction_context("v,,,", Direction::ToRu, "Ну ", 0.0);
    assert!(
        v3.is_none() || v3.as_deref() == Some("мббб"),
        "unexpected v,,, -> {v3:?}"
    );
}

#[test]
fn confidence_uses_signed_evidence() {
    let positive = decide_context("ghbdtn", Direction::ToRu, "Я хочу сказать ", 0.0);
    let contradicted = decide_context("ghbdtn", Direction::ToRu, "The price is $5 and ", 0.0);
    assert_eq!(positive.action, Action::Replace);
    assert_eq!(contradicted.action, Action::Replace);
    assert!(positive.confidence > contradicted.confidence + 0.2);
    assert!(contradicted.confidence < 0.55);

    let ru_info = analyze_context("Привет, ");
    assert_eq!(decide_with_context("cfg", Direction::ToRu, &ru_info, 0.0).as_deref(), Some("сап"));
    let quote_info = analyze_context("Он написал « ");
    assert_eq!(
        decide_with_context("'n", Direction::ToRu, &quote_info, 0.0),
        None
    );
    let cmd_info = analyze_context("Мы запустили ssh ");
    assert_eq!(
        decide_with_context("ghbdtn", Direction::ToRu, &cmd_info, 0.0),
        None
    );
    let dialogue_quote = analyze_context("Он сказал: « Ну ");
    assert_eq!(
        decide_with_context("[p", Direction::ToRu, &dialogue_quote, 0.0).as_deref(),
        Some("хз")
    );
    assert_eq!(
        decide_with_context("'n", Direction::ToRu, &quote_info, 0.0),
        None
    );
}

#[test]
fn isolated_two_letter_collisions_require_sentence_evidence() {
    // `vs` is a valid English word/abbreviation colliding with `мы`. Neither
    // empty context nor a numeric session prior alone may flip it.
    for prior in [0.0, 0.2, 0.35, 0.45, 0.6, 0.9, 1.0] {
        let d = decide_context("vs", Direction::ToRu, "", prior);
        assert_eq!(d.action, Action::Keep, "vs prior={prior} got {:?}", d.output);
        assert_eq!(d.output, "vs");
        assert_eq!(correction_context("vs", Direction::ToRu, "", prior), None);
    }
    // Mirrors the Windows regression: a real Session prior after Russian text
    // still passes only a numeric value, and cannot override absent sentence
    // context for this ambiguous short collision.
    let mut s = Session::default();
    s.observe("Я постараюсь не мешать тебе ", "не");
    let p = s.prior();
    assert!(p > 0.3 && p <= 1.0, "prior={p}");
    assert_eq!(correction_context("vs", Direction::ToRu, "", p), None);
    assert_eq!(decide_context("vs", Direction::ToRu, "", p).action, Action::Keep);
    let empty = analyze_context("");
    assert_eq!(
        decide_with_context("vs", Direction::ToRu, &empty, p),
        None
    );

    // Real Russian sentence evidence still converts.
    assert_replace("vs", Direction::ToRu, "Я хочу ", "мы");
    assert_replace("vs", Direction::ToRu, "Я постараюсь не мешать тебе ", "мы");
    assert_keep("vs", Direction::ToRu, "I just don't know what to ", 0.0);

    // Near-tie slang collision keeps the acceptance rapid-continuation path.
    let jr = decide_context("jr", Direction::ToRu, "", 0.8);
    assert_eq!(jr.action, Action::Replace);
    assert_eq!(jr.output, "ок");

    // Adjacent two-letter valid English words isolated (empty or prior-only)
    // remain unchanged in both directions.
    for word in [
        "ok", "no", "hi", "of", "he", "on", "in", "at", "to", "is", "it", "be", "by",
        "do", "go", "if", "me", "my", "or", "so", "up", "us", "we", "am", "an", "as",
    ] {
        for dir in [Direction::ToRu, Direction::ToEn] {
            assert_keep(word, dir, "", 0.0);
            assert_keep(word, dir, "", 0.9);
        }
    }
}

#[test]
fn confidence_bounds_across_positives_and_keeps() {
    let samples = [
        ("ghbdtn", Direction::ToRu, "Я хочу сказать ", 0.0),
        ("cfg", Direction::ToRu, "Привет, ", 0.0),
        ("рудщ", Direction::ToEn, "She said ", 0.0),
        ("ghbdtn", Direction::ToRu, "I typed ", 0.0),
        ("ye", Direction::ToRu, "", 0.0),
        ("рудд", Direction::ToEn, "She wanted to say ", 0.0),
        ("CFG", Direction::ToRu, "Привет, ", 0.0),
        ("jhjij", Direction::ToRu, "Всё будет ", 0.0),
    ];
    for (token, dir, ctx, prior) in samples {
        let d = decide_context(token, dir, ctx, prior);
        assert!(d.confidence.is_finite());
        assert!((0.0..=1.0).contains(&d.confidence), "{token} {}", d.confidence);
        if d.action == Action::Replace {
            assert!(d.confidence >= 0.4, "{token} {}", d.confidence);
        } else {
            assert!(d.confidence >= 0.35, "{token} {}", d.confidence);
        }
    }
}
