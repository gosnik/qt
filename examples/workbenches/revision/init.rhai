fn activate() {
    #{surfaces: [sdk::surface("example.revision.workflow.inspect", "Revision workflow", "workflow")]}
}

fn fail(message) {
    throw "revision workflow: " + message;
}

fn runs(state) {
    if state.contains("runs") { state.runs } else { [] }
}

fn require(input, name) {
    if !input.contains(name) { fail("missing " + name); }
    input[name]
}

fn non_empty(input, name) {
    let value = require(input, name);
    if type_of(value) != "string" || value == "" { fail("invalid " + name); }
    let trimmed = value;
    trimmed.trim();
    if trimmed == "" { fail("blank " + name); }
    if value.len() > 256 { fail("too long: " + name); }
    value
}

fn find_run(saved, id) {
    for index in 0..saved.len() {
        if saved[index].id == id { return index; }
    }
    -1
}

fn bind(run, input) {
    if run.artifact_id != non_empty(input, "artifact_id")
        || run.artifact_revision != non_empty(input, "artifact_revision")
        || run.revision_evidence != non_empty(input, "revision_evidence") {
        fail("artifact or revision evidence does not match the run");
    }
}

fn writable(ctx, saved) {
    let id = non_empty(ctx.input, "run_id");
    let index = find_run(saved, id);
    if index < 0 { fail("unknown run"); }
    let run = saved[index];
    bind(run, ctx.input);
    [index, run]
}

fn write(ctx, saved, result) {
    #{result: result, state: #{runs: saved}, expected_revision: ctx.input.revision}
}

fn run(ctx) {
    let saved = runs(ctx.state);

    if ctx.command == "example.revision.workflow.show" {
        if ctx.input.contains("run_id") {
            let index = find_run(saved, non_empty(ctx.input, "run_id"));
            if index < 0 { fail("unknown run"); }
            return #{result: saved[index]};
        }
        return #{result: #{runs: saved}};
    }

    if ctx.command == "example.revision.workflow.start" {
        let id = non_empty(ctx.input, "run_id");
        if find_run(saved, id) >= 0 { fail("duplicate run"); }
        if saved.len() >= 8 { fail("retained run limit reached; cleanup a terminal run"); }
        let artifact_id = non_empty(ctx.input, "artifact_id");
        let artifact_revision = non_empty(ctx.input, "artifact_revision");
        let revision_evidence = non_empty(ctx.input, "revision_evidence");
        let created = #{
            id: id,
            artifact_id: artifact_id,
            artifact_revision: artifact_revision,
            revision_evidence: revision_evidence,
            status: "collecting",
            steps: []
        };
        saved.push(created);
        return write(ctx, saved, created);
    }

    if ctx.command == "example.revision.workflow.cleanup" {
        let limit = require(ctx.input, "limit");
        if type_of(limit) != "i64" || limit < 1 || limit > 8 { fail("invalid cleanup limit"); }
        let kept = [];
        let removed = [];
        for item in saved {
            if removed.len() < limit && (item.status == "completed" || item.status == "cancelled") {
                removed.push(item.id);
            } else {
                kept.push(item);
            }
        }
        if removed.len() == 0 { fail("no terminal runs to clean up"); }
        return write(ctx, kept, #{removed: removed});
    }

    let pair = writable(ctx, saved);
    let index = pair[0];
    let current = pair[1];

    if ctx.command == "example.revision.workflow.step" {
        if current.status != "collecting" { fail("steps require a collecting run"); }
        let step_id = non_empty(ctx.input, "step_id");
        let summary = non_empty(ctx.input, "summary");
        if current.steps.len() >= 16 { fail("step limit reached"); }
        for step in current.steps {
            if step.id == step_id { fail("duplicate step"); }
        }
        let step = #{id: step_id, summary: summary};
        if ctx.input.contains("depends_on") {
            let parents = ctx.input.depends_on;
            if type_of(parents) != "array" || parents.len() > current.steps.len() {
                fail("expected a list of earlier steps");
            }
            let seen = #{};
            for parent in parents {
                if type_of(parent) != "string" || seen.contains(parent) { fail("invalid dependency"); }
                let found = false;
                for prior in current.steps {
                    if prior.id == parent { found = true; break; }
                }
                if !found { fail("unknown dependency"); }
                seen[parent] = true;
            }
            step.depends_on = parents;
        }
        current.steps.push(step);
        saved[index] = current;
        return write(ctx, saved, current);
    }

    if ctx.command == "example.revision.workflow.review" {
        if current.status != "collecting" { fail("review requires a collecting run"); }
        let checklist = require(ctx.input, "checklist");
        if type_of(checklist) != "map" || checklist.len() != 4
            || !checklist.contains("artifact_identity") || checklist.artifact_identity != true
            || !checklist.contains("revision_evidence") || checklist.revision_evidence != true
            || !checklist.contains("no_source_read") || checklist.no_source_read != true
            || !checklist.contains("outcome_reviewed") || checklist.outcome_reviewed != true {
            fail("all explicit review checklist items must be acknowledged");
        }
        current.status = "reviewed";
        current.checklist = checklist;
        saved[index] = current;
        return write(ctx, saved, current);
    }

    if ctx.command == "example.revision.workflow.complete" {
        if current.status != "reviewed" { fail("completion requires a reviewed run"); }
        current.status = "completed";
        saved[index] = current;
        return write(ctx, saved, current);
    }

    if ctx.command == "example.revision.workflow.cancel" {
        if current.status != "collecting" && current.status != "reviewed" {
            fail("only an active run may be cancelled");
        }
        current.status = "cancelled";
        current.cancel_reason = non_empty(ctx.input, "reason");
        saved[index] = current;
        return write(ctx, saved, current);
    }

    fail("unknown revision workflow command");
}
