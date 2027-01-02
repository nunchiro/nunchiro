use super::*;

#[test]
fn a_question_waits_ten_minutes_whatever_the_answer_was() {
    let start = Instant::now();
    let mut kept = Answers::default();
    let app = "acme/app";
    assert!(due(&mut kept, app, start));
    assert!(!due(&mut kept, app, start), "one question at a time");
    let last = start + EVERY - Duration::from_secs(1);
    assert!(!due(&mut kept, app, last));
    assert!(due(&mut kept, app, start + EVERY));
    assert_eq!(EVERY, Duration::from_secs(600), "PRIVACY.md names it");
}

#[test]
fn at_most_ten_repositories_are_asked_in_ten_minutes() {
    let start = Instant::now();
    let mut kept = Answers::default();
    let repo = |n: usize| format!("acme/app{n}");
    for n in 0..pr_live::MAX_REPOS {
        assert!(due(&mut kept, &repo(n), start), "{n}");
    }
    let more = repo(pr_live::MAX_REPOS);
    assert!(!due(&mut kept, &more, start));
    // It takes the first place that ends.
    assert!(due(&mut kept, &more, start + EVERY));
    assert_eq!(pr_live::MAX_REPOS, 10);
}

#[test]
fn output_that_is_no_list_is_an_error() {
    for out in ["", "{}", "[{\"number\":1}]", "gh: not a list"] {
        assert!(parse("acme/app", out.as_bytes()).is_err(), "{out}");
    }
    assert_eq!(parse("acme/app", b"[]"), Ok((HashMap::new(), vec![])));
}

/// Two copies of a repository can have different default branches; one answer serves both.
#[test]
fn the_answer_is_kept_by_the_branch_merged_into() {
    let (both, one) = ("a".repeat(40), "b".repeat(40));
    let rows = [(1, "main", &both), (2, "next", &both), (3, "next", &one)].map(|(n, base, head)| {
        let url = format!("https://github.com/acme/app/pull/{n}");
        serde_json::json!({"number":n,"url":url,"state":"MERGED","baseRefName":base,"headRefOid":head,"mergedAt":"T"})
    });
    let (answer, merges) =
        parse("acme/app", serde_json::json!(rows).to_string().as_bytes()).unwrap();
    assert_eq!(answer["main"], Heads::from([(both.clone(), 1)]));
    assert_eq!(answer["next"], Heads::from([(both, 2), (one, 3)]));
    let first = serde_json::json!({"repo":"acme/app","number":1,"base":"main","merge_commit":null,"merged_at":"T"});
    assert_eq!((merges.len(), &merges[0]), (3, &first));
}
