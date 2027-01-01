//! Identical CPU work for the companion process and desktop probe.
use qt_core::{
    message::{Message, UserContent},
    provider::Request,
};
use qt_runtime::qt_llama::{
    GenerateOptions, InstanceTag, LlamaRuntime, provider::make_generate_request,
};

pub fn generate(runtime: &LlamaRuntime, count: usize) -> anyhow::Result<()> {
    let request = Request {
        model: "smol".into(),
        messages: vec![Message::User {
            content: UserContent::Text(format!(
                "Story {count}. Write a long adventure story about a river."
            )),
            timestamp: None,
        }],
        max_tokens: 128,
        ..Default::default()
    };
    let result = runtime.generate(
        make_generate_request(runtime.settings(), &request, &GenerateOptions::default())?,
        InstanceTag::Chat,
    )?;
    if result.text.is_empty() {
        anyhow::bail!("Empty generation");
    }
    Ok(())
}
