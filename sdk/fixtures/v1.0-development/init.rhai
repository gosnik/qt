fn activate() {
    #{
        views: [sdk::graph("example.development.workbench.calls", "Code relationships", "calls")],
        layouts: [#{
            id: "example.development.workbench.main",
            title: "Development",
            graph: "example.development.workbench.calls",
            panels: ["Explorer", "Editor", "Assistant", "Threads"]
        }]
    }
}
