// Return only page-local IDs. Source locations stay with the host.
fn navigation_page(input) {
    let ids = [];
    let i = input.labels.len();
    while i > 0 {
        i -= 1;
        if input.labels[i].starts_with("Chapter ") {
            ids.push(i);
        }
    }
    ids
}
