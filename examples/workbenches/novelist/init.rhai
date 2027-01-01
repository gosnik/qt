import "views.rhai" as views;

fn activate() {
    #{
        views: [views::story()],
        surfaces: [
            sdk::surface("example.novelist.workbench.manuscript", "Manuscript", "manuscript"),
            sdk::surface("example.novelist.workbench.timeline", "Timeline", "timeline"),
            sdk::surface("example.novelist.workbench.canvas", "Corkboard", "canvas"),
            sdk::surface("example.novelist.workbench.outline", "Outline", "outline"),
            sdk::surface("example.novelist.workbench.draft_preview", "Draft preview", "draft_preview"),
            sdk::surface("example.novelist.workbench.story_memory", "Story Memory", "story_memory")
        ],
        actions: [
            sdk::action("example.novelist.workbench.show_outline", "Outline", "outline"),
            sdk::action("example.novelist.workbench.show_draft_preview", "Draft preview", "draft_preview"),
            sdk::action("example.novelist.workbench.link_scene", "Add as scene", "link_scene"),
            sdk::action("example.novelist.workbench.new_scene", "New scene", "new_scene"),
            sdk::action("example.novelist.workbench.chapters", "Chapters", "chapters"),
            sdk::action("example.novelist.workbench.versions", "Versions", "versions"),
            sdk::action("example.novelist.workbench.story_bible", "Story bible", "story_bible"),
            sdk::action("example.novelist.workbench.editions", "Editions", "editions"),
            sdk::action("example.novelist.workbench.story_context", "Prepare story context", "story_context"),
            sdk::action("example.novelist.workbench.writer_style", "Writer Style", "writer_style"),
            sdk::action("example.novelist.workbench.research", "Research", "research"),
            sdk::action("example.novelist.workbench.branches", "Branches", "branches"),
            sdk::action("example.novelist.workbench.preview", "Reader preview", "preview"),
            sdk::action("example.novelist.workbench.publishing", "Interactive publishing", "publishing"),
            sdk::action("example.novelist.workbench.publish", "Publish", "publish")
        ],
        activities: [#{
            kind: "novel",
            id: "example.novelist.workbench.novel.activity",
            title: "Novel",
            tone: "prose",
            overview: "Story and manuscript context",
            navigator: ["Story", "World", "Narrative", "Files"],
            surface: "Editor",
            context: ["Scene", "POV", "Location", "Story time"],
            create: ["new_draft", "example.novelist.workbench.new_scene"],
            layouts: ["example.novelist.workbench.main", "Write"],
            review: "Prose proposals",
            extensions: ["md", "markdown"]
        }],
        layouts: [#{
            id: "example.novelist.workbench.main",
            title: "Novelist",
            graph: "example.novelist.workbench.story",
            panels: [
                "example.novelist.workbench.manuscript",
                "Editor",
                "example.novelist.workbench.timeline",
                "example.novelist.workbench.canvas",
                "example.novelist.workbench.story_memory",
                "example.novelist.workbench.outline",
                "Assistant"
            ]
        }]
    }
}
