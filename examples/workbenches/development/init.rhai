fn activate() {
    #{
        views: [sdk::graph("example.development.workbench.calls", "Code relationships", "calls")],
        activities: [#{
            kind: "software",
            id: "example.development.workbench.software.activity",
            title: "Software",
            tone: "compact",
            overview: "Diff and tests",
            navigator: ["Files", "Symbols"],
            surface: "Editor",
            context: ["File", "Selection", "Diagnostics"],
            create: ["new_draft"],
            layouts: ["example.development.workbench.main", "Develop"],
            review: "Diff and tests",
            extensions: ["rs", "c", "h", "cpp", "js", "ts"]
        }],
        layouts: [#{
            id: "example.development.workbench.main",
            title: "Development",
            graph: "example.development.workbench.calls",
            panels: ["Explorer", "Editor", "Assistant", "Threads"]
        }]
    }
}
