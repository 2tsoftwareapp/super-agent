//! The issue's acceptance criteria, on a sample project with 15 requirements.

use std::fs;
use std::path::Path;
use traceability::{build, check_failures, confirm, Matrix, Options, Status};

const VIEW: Options = Options {
    suggest: true,
    record_new: true,
};

/// (requirement, file, function that satisfies it, body)
const SAMPLE: [(&str, &str, &str, &str); 15] = [
    (
        "create accounts with an email address",
        "src/accounts.ts",
        "createAccount",
        "return db.insert({ email });",
    ),
    (
        "validate email address format",
        "src/accounts.ts",
        "validateEmail",
        "return /@/.test(email);",
    ),
    (
        "reset a forgotten password",
        "src/auth.ts",
        "resetPassword",
        "mailer.send(email, token());",
    ),
    (
        "lock an account after five failed login attempts",
        "src/auth.ts",
        "lockAfterFailedLogins",
        "if (attempts >= 5) account.locked = true;",
    ),
    (
        "expire idle sessions after thirty minutes",
        "src/session.ts",
        "expireIdleSessions",
        "if (idleMinutes > 30) session.end();",
    ),
    (
        "record every security event in an audit log",
        "src/audit.ts",
        "recordSecurityEvent",
        "auditLog.append(event);",
    ),
    (
        "upload a profile photo",
        "src/profile.ts",
        "uploadProfilePhoto",
        "storage.put(photo);",
    ),
    (
        "delete an account and its stored data",
        "src/profile.ts",
        "deleteAccountData",
        "db.remove(id); storage.purge(id);",
    ),
    (
        "export personal data as CSV",
        "src/export.ts",
        "exportPersonalDataCsv",
        "return rows.map(toCsv);",
    ),
    (
        "search albums by title",
        "src/albums.ts",
        "searchAlbumsByTitle",
        "return albums.filter((a) => a.title.includes(q));",
    ),
    (
        "share an album with a link",
        "src/albums.ts",
        "createShareLink",
        "return `/share/${album.id}`;",
    ),
    (
        "limit each upload to 10 megabytes",
        "src/upload.ts",
        "enforceUploadSizeLimit",
        "if (file.size > 10e6) throw new Error('too large');",
    ),
    (
        "generate thumbnails for images",
        "src/upload.ts",
        "generateThumbnail",
        "return resize(image, 128);",
    ),
    (
        "send a notification when a comment is added",
        "src/notify.ts",
        "notifyOnComment",
        "push(owner, comment);",
    ),
    (
        "rate limit requests to the public API",
        "src/api.ts",
        "rateLimitRequests",
        "if (bucket.count > 100) return 429;",
    ),
];

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn sample() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let mut spec = String::from("## Requirements\n");
    let mut sources = std::collections::BTreeMap::<&str, String>::new();
    for (i, (text, file, name, body)) in SAMPLE.iter().enumerate() {
        spec.push_str(&format!("- **FR-{:03}**: System MUST {text}\n", i + 1));
        sources.entry(file).or_default().push_str(&format!(
            "export function {name}(input) {{\n  {body}\n}}\n\n"
        ));
    }
    write(tmp.path(), "specs/001-photos/spec.md", &spec);
    for (file, content) in sources {
        write(tmp.path(), file, &content);
    }
    tmp
}

fn matrix(root: &Path) -> Matrix {
    build(root, None, VIEW).unwrap().remove(0)
}

#[test]
fn fifteen_requirements_get_relevant_suggestions() {
    let tmp = sample();
    let m = matrix(tmp.path());
    assert_eq!(m.rows.len(), 15);
    let relevant = m
        .rows
        .iter()
        .zip(SAMPLE)
        .filter(|(row, (_, file, name, _))| {
            row.suggestions
                .iter()
                .any(|s| s.file == *file && s.symbol == *name)
        })
        .count();
    assert!(relevant >= 12, "only {relevant}/15 suggestions were right");
}

#[test]
fn editing_a_linked_function_asks_for_a_re_check() {
    let tmp = sample();
    let root = tmp.path();
    write(
        root,
        "src/tagged.rs",
        "/// FR-001\npub fn create() -> u32 {\n    1\n}\n",
    );
    confirm(
        root,
        "001-photos",
        "FR-002",
        "src/accounts.ts",
        "validateEmail",
    )
    .unwrap();
    let before = matrix(root);
    assert_eq!(before.rows[0].status, Status::Implemented);
    assert_eq!(before.rows[1].status, Status::Implemented);

    // Re-indenting is not a change.
    write(
        root,
        "src/tagged.rs",
        "/// FR-001\npub fn create() -> u32 {\n\n        1\n}\n",
    );
    assert_eq!(matrix(root).rows[0].status, Status::Implemented);

    write(
        root,
        "src/tagged.rs",
        "/// FR-001\npub fn create() -> u32 {\n    2\n}\n",
    );
    let accounts = fs::read_to_string(root.join("src/accounts.ts")).unwrap();
    write(root, "src/accounts.ts", &accounts.replace("/@/", "/.+@.+/"));
    let after = matrix(root);
    assert_eq!(after.rows[0].status, Status::Drifted);
    assert_eq!(after.rows[1].status, Status::Drifted);

    traceability::accept(root, "001-photos", Some("FR-001")).unwrap();
    let accepted = matrix(root);
    assert_eq!(accepted.rows[0].status, Status::Implemented);
    assert_eq!(accepted.rows[1].status, Status::Drifted);

    // A removed declaration is drift too, until accepted.
    write(root, "src/accounts.ts", "export function other() {}\n");
    assert_eq!(matrix(root).rows[1].status, Status::Drifted);
    traceability::accept(root, "001-photos", None).unwrap();
    assert_eq!(matrix(root).rows[1].status, Status::Missing);
}

#[test]
fn check_fails_until_every_functional_requirement_has_a_test() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    write(
        root,
        "specs/001-a/spec.md",
        "- **FR-001**: a\n- **FR-012**: b\n- **SC-001**: fast\n",
    );
    write(root, "src/lib.rs", "// FR-001, FR-012\npub fn run() {}\n");
    write(root, "tests/a.rs", "#[test]\nfn test_fr001_runs() {}\n");
    let check = || check_failures(&build(root, None, Options::default()).unwrap());
    assert_eq!(check(), ["001-a FR-012: no test"]);
    // `--check` must not write into the project.
    assert!(!root.join("specs/001-a/trace.json").exists());

    write(root, "src/a.test.ts", "it(\"FR-012 works\", () => {});\n");
    assert!(check().is_empty());
}

#[test]
fn a_qualified_tag_binds_to_one_feature() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    write(root, "specs/001-a/spec.md", "- **FR-001**: a\n");
    write(root, "specs/002-b/spec.md", "- **FR-001**: b\n");
    write(root, "src/lib.rs", "// 002:FR-001\npub fn run() {}\n");
    let all = build(root, None, Options::default()).unwrap();
    assert_eq!(all[0].rows[0].status, Status::Missing);
    assert_eq!(all[1].rows[0].status, Status::Implemented);
}

#[test]
fn paths_outside_the_project_cannot_be_linked() {
    let tmp = sample();
    assert!(confirm(tmp.path(), "001-photos", "FR-001", "../x.rs", "f").is_err());
    assert!(confirm(
        tmp.path(),
        "../..",
        "FR-001",
        "src/api.ts",
        "rateLimitRequests"
    )
    .is_err());
}

#[test]
fn concurrent_views_do_not_fail_on_the_trace_file() {
    let tmp = sample();
    write(
        tmp.path(),
        "src/tagged.rs",
        "// FR-001\npub fn create() {}\n",
    );
    for _ in 0..20 {
        let _ = fs::remove_file(tmp.path().join("specs/001-photos/trace.json"));
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| build(tmp.path(), None, VIEW).unwrap());
            }
        });
    }
}

#[test]
fn callers_of_linked_code_are_suggested() {
    let dir = tempfile::tempdir().unwrap();
    let write = |rel: &str, text: &str| {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("specs/001-a/spec.md", "- **FR-001**: Zebra quokka.\n");
    write("src/pay.rs", "// FR-001\npub fn charge() {}\n");
    write(
        "tests/flow.rs",
        "#[test]\nfn end_to_end() {\n    charge();\n}\n",
    );
    let options = traceability::Options {
        suggest: true,
        record_new: false,
    };
    let mut matrix = traceability::build(dir.path(), None, options)
        .unwrap()
        .remove(0);

    let queries = traceability::reference_queries(&matrix, 10);
    assert_eq!(queries.len(), 1);
    assert_eq!((queries[0].line, queries[0].column), (2, 8));

    let at = |file: &str, line| traceability::Reference {
        requirement: "FR-001".into(),
        file: dir.path().join(file),
        line,
    };
    // A use outside the project and a repeated one are ignored.
    let outside = traceability::Reference {
        file: std::env::current_exe().unwrap(),
        ..at("tests/flow.rs", 1)
    };
    traceability::add_reference_suggestions(
        dir.path(),
        &mut matrix,
        &[at("tests/flow.rs", 3), at("tests/flow.rs", 3), outside],
    );
    let suggested = &matrix.rows[0].suggestions;
    assert_eq!(suggested[0].symbol, "end_to_end");
    assert!(suggested[0].test);
    assert_eq!(
        suggested
            .iter()
            .filter(|s| s.symbol == "end_to_end")
            .count(),
        1
    );
}
