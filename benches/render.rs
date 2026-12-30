//! Run with `cargo bench --bench render`. Times include parsing, layout and output.
use rustdown::{LinkStyle, RenderOptions, render_markdown_with_options};
use std::{hint::black_box, time::Instant};
use termcolor::Buffer;

fn measure(name: &str, input: &str, options: RenderOptions) {
    let mut output = Buffer::ansi();
    let mut render = || {
        output.clear();
        render_markdown_with_options(input, &options, &mut output).unwrap();
        black_box(output.as_slice());
    };
    render(); // Warm up and reserve the output buffer outside the timed samples.
    let mut times = [0.0; 9];
    for time in &mut times {
        let start = Instant::now();
        render();
        *time = start.elapsed().as_secs_f64() * 1_000.0;
    }
    times.sort_by(f64::total_cmp);
    println!("{name:20} {:9.3} ms (median)", times[times.len() / 2]);
}

fn main() {
    measure(
        "mixed Markdown",
        &include_str!("../references/rendering-audit.md").repeat(20),
        RenderOptions::default(),
    );
    let prose = "A quick **bold** word and some plain text. ".repeat(2_000);
    for width in [80, 1_000] {
        measure(
            &format!("prose ({width} cols)"),
            &prose,
            RenderOptions {
                width,
                ..Default::default()
            },
        );
    }
    measure(
        "Unicode",
        &"東京 👩‍💻 cafe\u{301} and more text. ".repeat(2_000),
        RenderOptions::default(),
    );
    measure(
        "long table cell",
        &format!(
            "| Name | Value |\n| --- | --- |\n| x | {} |\n",
            "a".repeat(16_000)
        ),
        RenderOptions::default(),
    );
    measure(
        "wrapped code",
        &format!("```\n{}\n```", "\tlet x = 1; ".repeat(5_000)),
        RenderOptions {
            wrap_code: true,
            ..Default::default()
        },
    );
    let links: String = (0..5_000)
        .map(|i| format!("[link](https://example.org/{i}) "))
        .collect();
    measure(
        "reference links",
        &links,
        RenderOptions {
            links: LinkStyle::Reference,
            ..Default::default()
        },
    );
}
