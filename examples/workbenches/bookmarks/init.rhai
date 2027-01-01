fn activate() {
    #{views: [], layouts: []}
}

fn bookmarks(state) {
    if state.contains("bookmarks") {
        state.bookmarks
    } else {
        []
    }
}

fn run(ctx) {
    let saved = bookmarks(ctx.state);

    if ctx.command == "example.bookmarks.save" {
        saved.push(ctx.input.bookmark);
        return #{
            result: #{bookmarks: saved},
            state: #{bookmarks: saved},
            expected_revision: ctx.input.revision
        };
    }

    if ctx.command == "example.bookmarks.list" {
        return #{result: #{bookmarks: saved}};
    }

    if ctx.command == "example.bookmarks.template" {
        return #{result: ctx.assets.note};
    }

    throw "unknown bookmarks command";
}
