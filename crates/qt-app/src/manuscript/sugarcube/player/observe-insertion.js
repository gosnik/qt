// A disabled field, a button or a read-only passage cannot receive text.
(() => {
    let field = document.activeElement;
    while (field?.shadowRoot?.activeElement) field = field.shadowRoot.activeElement;
    if (!field?.isConnected || !(field.isContentEditable ||
            field.matches("input:read-write, textarea:read-write"))) return null;

    let units = null;
    const observe = event => {
        if (event.isTrusted && event.target === field && event.inputType === "insertText")
            units = event.data?.length ?? null;
    };
    field.addEventListener("input", observe, true);
    return () => {
        field.removeEventListener("input", observe, true);
        return units;
    };
})()
