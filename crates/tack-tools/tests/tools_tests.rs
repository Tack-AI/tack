//! Integration tests for the built-in tools on temp directories.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use serde_json::{Value, json};
use tack_agent_core::AgentTool;
use tack_tools::*;
use tokio_util::sync::CancellationToken;

fn noop_update(_: tack_agent_core::AgentToolResult) {}

async fn run_tool(tool: &dyn AgentTool, params: Value) -> Result<String, String> {
    // The agent loop runs prepare_arguments + validation in preflight;
    // mirror that here.
    let params = tool.prepare_arguments(params);
    tool.validate_arguments(&params)?;
    let result = tool
        .execute("test-call", params, CancellationToken::new(), &noop_update)
        .await?;
    Ok(result
        .content
        .iter()
        .filter_map(|b| match b {
            tack_ai::InputContentBlock::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n"))
}

fn services_in(dir: &tempfile::TempDir) -> ToolServices {
    tack_tools::default_services(dir.path().to_path_buf())
}

#[tokio::test]
async fn write_then_read_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let services = services_in(&dir);
    let write = WriteTool::new(services.clone());
    let read = ReadTool::new(services);

    let out = run_tool(
        &write,
        json!({"path": "sub/hello.txt", "content": "line1\nline2\nline3"}),
    )
    .await
    .unwrap();
    assert!(out.contains("Successfully wrote"));

    let out = run_tool(&read, json!({"path": "sub/hello.txt"}))
        .await
        .unwrap();
    assert_eq!(out, "line1\nline2\nline3");

    // Offset/limit.
    let out = run_tool(
        &read,
        json!({"path": "sub/hello.txt", "offset": 2, "limit": 1}),
    )
    .await
    .unwrap();
    assert!(out.starts_with("line2"));
    assert!(out.contains("more lines in file"));

    // Offset out of bounds.
    let err = run_tool(&read, json!({"path": "sub/hello.txt", "offset": 99}))
        .await
        .unwrap_err();
    assert!(err.contains("beyond end of file"));
}

#[tokio::test]
async fn write_creates_the_written_path_not_a_compatibility_variant() {
    let dir = tempfile::tempdir().unwrap();
    let write = WriteTool::new(services_in(&dir));
    let cases = [
        ("my\u{3000}notes.md", "my notes.md"),
        (
            "Screenshot 2024-01-01 at 10.00.00 AM.png",
            "Screenshot 2024-01-01 at 10.00.00\u{202F}AM.png",
        ),
        ("Capture d'écran.txt", "Capture d’écran.txt"),
    ];
    for (index, (written, variant)) in cases.into_iter().enumerate() {
        std::fs::write(dir.path().join(variant), format!("variant {index}")).unwrap();
        run_tool(
            &write,
            json!({"path": written, "content": format!("written {index}")}),
        )
        .await
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join(written)).unwrap(),
            format!("written {index}")
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join(variant)).unwrap(),
            format!("variant {index}")
        );
    }

    run_tool(
        &write,
        json!({"path": "@types/global.d.ts", "content": "declare global {}\n"}),
    )
    .await
    .unwrap();
    assert!(
        dir.path().join("@types/global.d.ts").is_file(),
        "a leading @ is part of the directory name"
    );
    assert!(!dir.path().join("types/global.d.ts").exists());
}

#[tokio::test]
async fn read_edit_ls_grep_and_find_share_the_same_path_fallback() {
    let dir = tempfile::tempdir().unwrap();
    let plain_dir = dir.path().join("my dir");
    std::fs::create_dir(&plain_dir).unwrap();
    std::fs::write(plain_dir.join("notes.txt"), "before").unwrap();
    let services = services_in(&dir);
    let unicode_dir = "my\u{3000}dir";
    let unicode_file = "my\u{3000}dir/notes.txt";

    let read = ReadTool::new(services.clone());
    let out = run_tool(&read, json!({"path": unicode_file}))
        .await
        .unwrap();
    assert_eq!(out, "before");

    let edit = EditTool::new(services.clone());
    let out = run_tool(
        &edit,
        json!({
            "path": unicode_file,
            "edits": [{"oldText": "before", "newText": "after"}]
        }),
    )
    .await
    .unwrap();
    assert!(out.contains("my dir/notes.txt"), "{out}");
    assert!(!out.contains(unicode_file), "{out}");
    assert_eq!(
        std::fs::read_to_string(plain_dir.join("notes.txt")).unwrap(),
        "after"
    );

    let ls = LsTool::new(services.clone());
    let out = run_tool(&ls, json!({"path": unicode_dir})).await.unwrap();
    assert_eq!(out, "notes.txt");

    let grep = GrepTool::new(services.clone());
    let out = run_tool(&grep, json!({"pattern": "after", "path": unicode_dir}))
        .await
        .unwrap();
    assert_eq!(out, "notes.txt:1: after");

    let find = FindTool::new(services);
    let out = run_tool(&find, json!({"pattern": "*.txt", "path": unicode_dir}))
        .await
        .unwrap();
    assert_eq!(out, "notes.txt");
    assert!(
        !dir.path().join(unicode_dir).exists(),
        "fallback must not create or switch to the Unicode-space path"
    );
}

#[tokio::test]
async fn read_and_edit_prefer_the_written_path_over_a_real_sibling() {
    let dir = tempfile::tempdir().unwrap();
    let written = "meeting\u{3000}notes.md";
    let sibling = "meeting notes.md";
    std::fs::write(dir.path().join(written), "before written").unwrap();
    std::fs::write(dir.path().join(sibling), "before sibling").unwrap();
    let services = services_in(&dir);

    let read = ReadTool::new(services.clone());
    let out = run_tool(&read, json!({"path": written})).await.unwrap();
    assert_eq!(out, "before written");

    let edit = EditTool::new(services);
    run_tool(
        &edit,
        json!({
            "path": written,
            "edits": [{"oldText": "before", "newText": "after"}]
        }),
    )
    .await
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join(written)).unwrap(),
        "after written"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join(sibling)).unwrap(),
        "before sibling"
    );
}

#[tokio::test]
async fn waiting_edit_selects_its_path_after_the_earlier_mutation() {
    use std::future::Future as _;

    let dir = tempfile::tempdir().unwrap();
    let written = "meeting\u{3000}notes.md";
    let fallback = "meeting notes.md";
    std::fs::write(dir.path().join(written), "before written").unwrap();
    std::fs::write(dir.path().join(fallback), "before fallback").unwrap();
    let services = services_in(&dir);
    let edit = EditTool::new(services.clone());

    // Model an edit queued behind an earlier mutation. Polling once must park
    // it on the lock before it probes any candidate.
    let earlier_mutation = services.mutation_lock.lock().await;
    let mut call = Box::pin(edit.execute(
        "queued-edit",
        json!({
            "path": written,
            "edits": [{"oldText": "before", "newText": "after"}]
        }),
        CancellationToken::new(),
        &noop_update,
    ));
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(call.as_mut().poll(&mut context).is_pending());

    std::fs::remove_file(dir.path().join(written)).unwrap();
    std::fs::write(dir.path().join(fallback), "before fallback").unwrap();
    drop(earlier_mutation);
    call.await.unwrap();

    assert_eq!(
        std::fs::read_to_string(dir.path().join(fallback)).unwrap(),
        "after fallback"
    );
    assert!(!dir.path().join(written).exists());
}

#[tokio::test]
async fn read_image_results_name_each_file_and_the_fallback_spelling() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("shots")).unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(1, 1)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let png = png.into_inner();
    std::fs::write(dir.path().join("shots/a.png"), &png).unwrap();
    std::fs::write(dir.path().join("shots/b.png"), &png).unwrap();
    std::fs::write(dir.path().join("shots/plain space.png"), &png).unwrap();
    std::fs::write(dir.path().join("shots/broken.png"), "not a png").unwrap();
    let read = ReadTool::new(services_in(&dir));

    for name in ["a.png", "b.png"] {
        let out = run_tool(&read, json!({"path": format!("shots/{name}")}))
            .await
            .unwrap();
        assert_eq!(out, format!("Read image file shots/{name} [image/png]"));
    }
    let out = run_tool(&read, json!({"path": "shots/plain\u{00A0}space.png"}))
        .await
        .unwrap();
    assert_eq!(out, "Read image file shots/plain space.png [image/png]");

    let out = run_tool(&read, json!({"path": "shots/broken.png"}))
        .await
        .unwrap();
    assert!(
        out.starts_with("Read image file shots/broken.png [image/png]\n"),
        "{out}"
    );
    assert!(out.contains("[Image omitted:"), "{out}");
}

#[tokio::test]
async fn edit_exact_and_fuzzy() {
    let dir = tempfile::tempdir().unwrap();
    let services = services_in(&dir);
    std::fs::write(
        dir.path().join("a.rs"),
        "fn main() {\n    println!(\"hi\");\n}\n",
    )
    .unwrap();

    let edit = EditTool::new(services.clone());
    let out = run_tool(
        &edit,
        json!({
            "path": "a.rs",
            "edits": [{ "oldText": "println!(\"hi\");", "newText": "println!(\"bye\");" }]
        }),
    )
    .await
    .unwrap();
    assert!(out.contains("Successfully replaced 1 block"));
    assert!(
        std::fs::read_to_string(dir.path().join("a.rs"))
            .unwrap()
            .contains("bye")
    );

    // Legacy single-edit arguments (oldText/newText at top level).
    let out = run_tool(
        &edit,
        json!({"path": "a.rs", "oldText": "bye", "newText": "hi again"}),
    )
    .await
    .unwrap();
    assert!(out.contains("Successfully replaced"));

    // Missing text errors.
    let err = run_tool(
        &edit,
        json!({"path": "a.rs", "edits": [{"oldText": "nope", "newText": "x"}]}),
    )
    .await
    .unwrap_err();
    assert!(err.contains("Could not find"));
}

/// Anchor ranges and replace-all go through the same prepare/validate path
/// the agent loop uses; a single range object in `edits` is normalized into
/// the array form.
#[tokio::test]
async fn edit_range_and_replace_all() {
    let dir = tempfile::tempdir().unwrap();
    let services = services_in(&dir);
    std::fs::write(
        dir.path().join("b.txt"),
        "head\n// BEGIN\nold\n// END\ntail\n",
    )
    .unwrap();
    let edit = EditTool::new(services.clone());

    let out = run_tool(
        &edit,
        json!({
            "path": "b.txt",
            "edits": { "from": "// BEGIN", "to": "// END", "newText": "x\n" }
        }),
    )
    .await
    .unwrap();
    assert!(out.contains("Successfully replaced 1 block"), "{out}");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("b.txt")).unwrap(),
        "head\nx\n// END\ntail\n"
    );

    std::fs::write(dir.path().join("c.txt"), "foo foo\n").unwrap();
    let out = run_tool(
        &edit,
        json!({
            "path": "c.txt",
            "edits": [{ "oldText": "foo", "newText": "bar", "all": true, "count": 2 }]
        }),
    )
    .await
    .unwrap();
    assert!(out.contains("Successfully replaced 2 block"), "{out}");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("c.txt")).unwrap(),
        "bar bar\n"
    );
}

/// A multi-hunk call reports every failing edit in one rejection (instead of
/// discovering them one round-trip at a time) and leaves the file untouched.
#[tokio::test]
async fn edit_reports_all_failed_hunks() {
    let dir = tempfile::tempdir().unwrap();
    let services = services_in(&dir);
    std::fs::write(dir.path().join("a.txt"), "abc\n").unwrap();
    let edit = EditTool::new(services);
    let err = run_tool(
        &edit,
        json!({
            "path": "a.txt",
            "edits": [
                { "oldText": "nope", "newText": "x" },
                { "oldText": "missing", "newText": "y" }
            ]
        }),
    )
    .await
    .unwrap_err();
    assert!(err.contains("edits[0]:"), "{err}");
    assert!(err.contains("edits[1]:"), "{err}");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "abc\n"
    );
}

#[tokio::test]
async fn edit_preserves_crlf() {
    let dir = tempfile::tempdir().unwrap();
    let services = services_in(&dir);
    std::fs::write(dir.path().join("win.txt"), "a\r\nb\r\nc\r\n").unwrap();

    let edit = EditTool::new(services);
    run_tool(
        &edit,
        json!({"path": "win.txt", "edits": [{"oldText": "b", "newText": "B"}]}),
    )
    .await
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("win.txt")).unwrap(),
        "a\r\nB\r\nc\r\n"
    );
}

#[tokio::test]
async fn ls_and_find_and_grep() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src/nested")).unwrap();
    std::fs::write(dir.path().join("src/main.rs"), "fn main() {}\n").unwrap();
    std::fs::write(dir.path().join("src/nested/lib.rs"), "pub fn helper() {}\n").unwrap();
    std::fs::write(dir.path().join("README.md"), "# hello\n").unwrap();

    let services = services_in(&dir);

    let ls = LsTool::new(services.clone());
    let out = run_tool(&ls, json!({})).await.unwrap();
    assert!(out.contains("README.md"));
    assert!(out.contains("src/"));

    let find = FindTool::new(services.clone());
    let out = run_tool(&find, json!({"pattern": "**/*.rs"}))
        .await
        .unwrap();
    assert!(out.contains("src/main.rs"));
    assert!(out.contains("src/nested/lib.rs"));
    assert!(!out.contains("README.md"));

    let grep = GrepTool::new(services.clone());
    let out = run_tool(&grep, json!({"pattern": "fn main"}))
        .await
        .unwrap();
    assert!(out.contains("src/main.rs:1: fn main() {}"));

    // Grep with context.
    let out = run_tool(&grep, json!({"pattern": "helper", "context": 0}))
        .await
        .unwrap();
    assert!(out.contains("src/nested/lib.rs:1: pub fn helper() {}"));

    // Grep literal + case insensitive.
    let out = run_tool(
        &grep,
        json!({"pattern": "FN MAIN", "literal": true, "ignoreCase": true}),
    )
    .await
    .unwrap();
    assert!(out.contains("main.rs"));

    // No matches.
    let out = run_tool(&grep, json!({"pattern": "zzz-no-match"}))
        .await
        .unwrap();
    assert_eq!(out, "No matches found");
}

#[tokio::test]
async fn bash_echo_and_exit_code() {
    let dir = tempfile::tempdir().unwrap();
    let services = services_in(&dir);
    if services.shell.is_none() {
        eprintln!("no shell available, skipping bash test");
        return;
    }
    let bash = BashTool::new(services);

    let out = run_tool(&bash, json!({"command": "echo hello && pwd"}))
        .await
        .unwrap();
    assert!(out.contains("hello"));

    let err = run_tool(&bash, json!({"command": "exit 3"}))
        .await
        .unwrap_err();
    assert!(err.contains("exited with code 3"));
}

#[tokio::test]
async fn bash_timeout_kills_process() {
    let dir = tempfile::tempdir().unwrap();
    let services = services_in(&dir);
    if services.shell.is_none() {
        return;
    }
    let bash = BashTool::new(services);
    let start = std::time::Instant::now();
    let err = run_tool(&bash, json!({"command": "sleep 30", "timeout": 1}))
        .await
        .unwrap_err();
    assert!(err.contains("timed out"), "unexpected error: {err}");
    assert!(start.elapsed() < std::time::Duration::from_secs(10));
}

#[tokio::test]
async fn bash_cancel_kills_process_tree() {
    let dir = tempfile::tempdir().unwrap();
    let services = services_in(&dir);
    if services.shell.is_none() {
        return;
    }
    let bash = Arc::new(BashTool::new(services));
    let cancel = CancellationToken::new();
    let cancel2 = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        cancel2.cancel();
    });
    let result = bash
        .execute("t", json!({"command": "sleep 30"}), cancel, &noop_update)
        .await;
    let err = result.unwrap_err();
    assert!(err.contains("aborted"), "unexpected error: {err}");
}

#[tokio::test]
async fn bash_large_output_truncated_to_tail() {
    let dir = tempfile::tempdir().unwrap();
    let services = services_in(&dir);
    if services.shell.is_none() {
        return;
    }
    let bash = BashTool::new(services);
    let out = run_tool(
        &bash,
        json!({"command": "for i in $(seq 1 3000); do echo line-$i; done"}),
    )
    .await
    .unwrap();
    assert!(out.contains("line-3000"));
    assert!(!out.contains("line-1\n"));
    assert!(out.contains("Showing lines"));
    assert!(out.contains("Full output:"));
}

#[tokio::test]
async fn bash_long_line_before_blank_line_is_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let services = services_in(&dir);
    if services.shell.is_none() {
        return;
    }
    let bash = BashTool::new(services);
    let out = run_tool(
        &bash,
        json!({"command": r#"printf 'first line\n'; head -c 60000 /dev/zero | tr '\000' 'y'; printf 'END\n\n'"#}),
    )
    .await
    .unwrap();
    assert!(out.contains("END"), "lost long-line tail: {out}");
    assert!(
        out.contains("Showing last 50.0KB of line 2"),
        "wrong partial-line footer: {out}"
    );
    assert!(!out.starts_with("(no output)"), "unexpected output: {out}");
}

#[tokio::test]
async fn schema_validation_rejects_bad_params() {
    let dir = tempfile::tempdir().unwrap();
    let services = services_in(&dir);
    let read = ReadTool::new(services);
    assert!(read.validate_arguments(&json!({"path": 42})).is_err());
    assert!(read.validate_arguments(&json!({"path": "ok"})).is_ok());
}
