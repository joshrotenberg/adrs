//! Property tests: what the repository writes, it reads back.

use adrs_core::{AdrStatus, LinkKind, Repository};
use proptest::prelude::*;
use tempfile::TempDir;

fn title() -> impl Strategy<Value = String> {
    "[A-Za-z][A-Za-z0-9]{0,8}( [A-Za-z0-9]{1,8}){0,4}"
}

fn status() -> impl Strategy<Value = AdrStatus> {
    prop_oneof![
        Just(AdrStatus::Proposed),
        Just(AdrStatus::Accepted),
        Just(AdrStatus::Deprecated),
        "[A-Z][a-z]{2,8}( [a-z]{1,8}){0,6}".prop_map(AdrStatus::Custom),
        // Custom statuses that open with a built-in word (#471).
        prop::sample::select(vec![
            "Proposed",
            "Accepted",
            "Deprecated",
            "Draft",
            "Rejected"
        ])
        .prop_flat_map(
            |w| "( [a-z]{1,8}){1,4}".prop_map(move |rest| AdrStatus::Custom(format!("{w}{rest}")))
        ),
    ]
}

/// The built-in status a status line starting with a keyword reads as.
fn leading_keyword(status: &AdrStatus) -> Option<AdrStatus> {
    let AdrStatus::Custom(c) = status else {
        return None;
    };
    let first = c.split_whitespace().next()?;
    match first.to_lowercase().as_str() {
        "proposed" | "accepted" | "deprecated" | "superseded" | "superceded" | "draft"
        | "rejected" => first.parse().ok(),
        _ => None,
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn title_status_and_links_read_back(
        first in title(),
        second in title(),
        status in status(),
        ng in any::<bool>(),
    ) {
        let temp = TempDir::new().unwrap();
        let repo = Repository::init(temp.path(), None, ng).unwrap();
        repo.new_adr(&first).unwrap();
        repo.new_adr(&second).unwrap();
        repo.set_status(2, status.clone(), None).unwrap();
        repo.link(3, 2, LinkKind::Amends, LinkKind::AmendedBy).unwrap();

        let two = repo.get(2).unwrap();
        let three = repo.get(3).unwrap();
        prop_assert_eq!(&two.title, &first);
        prop_assert_eq!(&three.title, &second);
        match leading_keyword(&status) {
            // A custom status that opens with a built-in word reads as that
            // word in compatible mode, but the link write keeps its full
            // text in the file (#471).
            Some(keyword) if !ng => {
                prop_assert_eq!(&two.status, &keyword);
                let text = std::fs::read_to_string(two.path.as_ref().unwrap()).unwrap();
                prop_assert!(text.contains(&status.to_string()), "{}", text);
            }
            // NextGen frontmatter stores a custom status in lower case.
            _ => prop_assert_eq!(
                two.status.to_string().to_lowercase(),
                status.to_string().to_lowercase()
            ),
        }
        prop_assert!(two.links.iter().any(|l| l.target == 3 && l.kind == LinkKind::AmendedBy), "{:?}", two.links);
        prop_assert!(three.links.iter().any(|l| l.target == 2 && l.kind == LinkKind::Amends), "{:?}", three.links);
    }
}
