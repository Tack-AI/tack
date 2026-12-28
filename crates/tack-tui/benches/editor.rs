//! Editor layout benchmarks for long prompts: steady cursor frames and the
//! render immediately after one-character edits.

#![allow(clippy::unwrap_used)]

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use tack_tui::component::Component;
use tack_tui::components::editor::Editor;
use tack_tui::input::{InputEvent, Key, KeyEvent};

const WIDTH: u16 = 100;
const LINES: usize = 1_000;

fn editor() -> Editor {
    let mut editor = Editor::new();
    editor.max_height = 12;
    editor.focused = true;
    editor.set_text(
        &(0..LINES)
            .map(|i| {
                format!("{i:04} prompt text with enough words to wrap across two terminal rows")
            })
            .collect::<Vec<_>>()
            .join("\n"),
    );
    editor.render(WIDTH);
    editor
}

fn bench_editor(c: &mut Criterion) {
    let mut group = c.benchmark_group("editor_long_prompt");

    group.bench_function("unchanged_frame", |b| {
        let mut editor = editor();
        b.iter(|| black_box(editor.render(black_box(WIDTH))));
    });

    group.bench_function("one_character_edit", |b| {
        b.iter_batched(
            editor,
            |mut editor| {
                editor.handle_input(&InputEvent::Key(KeyEvent::plain(Key::Char('x'))));
                black_box(editor.render(black_box(WIDTH)))
            },
            BatchSize::SmallInput,
        );
    });

    group.finish();
}

criterion_group!(benches, bench_editor);
criterion_main!(benches);
