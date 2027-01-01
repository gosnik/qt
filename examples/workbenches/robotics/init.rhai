fn activate() {
    #{
        surfaces: [sdk::surface("example.robotics.workbench.simulation", "Arm simulation", "simulation")],
        activities: [#{
            id: "example.robotics.workbench.robotics.activity",
            title: "Robotics",
            tone: "compact",
            overview: "Simulation before hardware",
            navigator: ["Robot", "Joints", "Runs", "Files"],
            surface: "example.robotics.workbench.simulation",
            create: [],
            context: ["Joint limits", "Live state"],
            layouts: [],
            review: "Simulation before hardware",
            extensions: ["urdf", "sdf"]
        }]
    }
}
