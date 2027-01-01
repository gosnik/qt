//! Compare a local offline edition to the saved reader after each operation.
use anyhow::Result;
use qt_novel::{Reader, ReaderPage};
use std::{fs, path::Path};

pub fn replay(root: &Path, reader: &Reader, html: &str, commands: &[&str]) -> Result<()> {
    let mut route = reader.route().unwrap();
    let mut script = String::from(
        r#"<script>
    (() => {
      const page = () => document.querySelector("article:not([hidden])");
      const choices = () => Array.from(page().querySelectorAll("button:not([hidden])"));
      function check(scene, labels, ending, locked, markdown) {
        const passages = page().querySelectorAll("[data-prose]:not([hidden]),[data-variant]:not([hidden])");
        if (passages.length !== 1 || passages[0].textContent.trim() !== markdown) throw Error("passage " + scene);
        if (page().dataset.scene !== scene ||
            JSON.stringify(choices().map(b => b.textContent)) !== JSON.stringify(labels) ||
            Boolean(page().querySelector(".ending")) !== ending ||
            document.getElementById("notice").textContent.startsWith("All choices") !== locked)
          throw Error(scene);
      }
      function take(label) { choices().find(b => b.textContent === label).click(); }
    "#,
    );
    for &command in commands {
        match command {
            "restart" | "back" => {
                if command == "restart" {
                    route = reader.route().unwrap();
                } else {
                    route.back();
                }
                script.push_str(&format!("document.getElementById('{command}').click();\n"));
            }
            label => {
                let ReaderPage::Scene { choices, .. } = reader.route_page(&route) else {
                    anyhow::bail!("Missing preview scene before {label}");
                };
                route.follow(
                    choices
                        .iter()
                        .find(|c| c.label == label)
                        .expect("available preview choice"),
                );
                script.push_str(&format!("take({});\n", serde_json::to_string(label)?));
            }
        }
        let ReaderPage::Scene {
            id,
            choices,
            ending,
            blocked,
            markdown,
            ..
        } = reader.route_page(&route)
        else {
            panic!("missing scene")
        };
        let labels: Vec<_> = choices.iter().map(|c| &c.label).collect();
        script.push_str(&format!(
            "check('{id}',{},{ending},{},{});\n",
            serde_json::to_string(&labels)?,
            blocked > 0 && labels.is_empty(),
            serde_json::to_string(&markdown)?
        ));
    }
    script.push_str("document.documentElement.dataset.verified = 'yes';})();</script>");
    let exercise = root.join("exercise.html");
    fs::write(
        &exercise,
        html.replace("</body>", &format!("{script}</body>")),
    )?;
    let output = std::process::Command::new(std::env::var("QT_NOVEL_BROWSER")?)
        .args([
            "--headless=new",
            "--disable-background-networking",
            "--disable-gpu",
            "--no-first-run",
            "--dump-dom",
        ])
        .arg(format!(
            "--user-data-dir={}",
            root.join("profile").display()
        ))
        .arg(exercise)
        .output()?;
    assert!(
        output.status.success()
            && String::from_utf8_lossy(&output.stdout).contains("data-verified=\"yes\""),
        "Offline reader diverged from preview: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}
