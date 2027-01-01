//! Focused CPU measurement. This excludes Bevy, GPU and presentation latency.
use super::*;

#[test]
#[ignore = "manual optimized transcript repaint measurement"]
fn measure_reply_repaint() {
    for width in [380., 540.] {
        for streaming in [false, true] {
            let ctx = egui::Context::default();
            let mut transcript = Transcript {
                local: true,
                cwd: "/work".into(),
                ..Default::default()
            };
            let mut blocks: Vec<_> = (0..32).map(|i| ContentBlock::Text { text: format!(
                "## Chapter {i}\n\nRead **the signal** before *the tide* changes. Check `Gate` against [the notes](notes/{i}.md#L4).\n\n- Blue lantern\n- Weather **clear**\n\nThe watcher looked toward the harbour, then out to sea."
            ) }).collect();
            let mut samples = Vec::new();
            let mut height = 0.;
            for frame in 0..220 {
                if streaming && let Some(ContentBlock::Text { text }) = blocks.last_mut() {
                    text.push_str(" tide");
                }
                let start = Instant::now();
                let mut output = ctx.run_ui(Default::default(), |ui| {
                    ui.set_max_width(width);
                    ui.set_clip_rect(egui::Rect::from_min_size(
                        ui.min_rect().min,
                        egui::vec2(width, 640.),
                    ));
                    for (i, b) in blocks.iter().enumerate() {
                        ui.push_id(i, |ui| {
                            transcript.block(ui, b, (i, 0), None, None, streaming && i == 31)
                        });
                    }
                    height = ui.min_rect().height();
                });
                output.textures_delta.clear();
                std::hint::black_box(output);
                if frame >= 20 {
                    samples.push(start.elapsed().as_micros());
                }
            }
            assert!(height > 640.);
            println!("repaint {width} {streaming} {height} {samples:?}");
        }
    }
}
