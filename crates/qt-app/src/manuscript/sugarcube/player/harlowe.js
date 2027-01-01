// Read only the current rendered visit. The probe is absent from exports.
(async () => {
    await document.fonts.ready;
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    const passage = Array.from(document.querySelectorAll('tw-passage')).at(-1);
    if (!passage) throw Error('Missing passage');
    // Capture the end of the stock fade, never wait indefinitely on story animations.
    const transitions = document.getAnimations().filter(a => a.effect?.target?.closest('tw-transition-container'));
    if (transitions.length) await Promise.race([
        Promise.allSettled(transitions.map(a => a.finished)),
        new Promise(resolve => setTimeout(resolve, 700))
    ]);
    const inspector = document.querySelector('tw-debugger');
    if (inspector) inspector.style.setProperty('visibility','hidden','important');
    const temporary = Array.from(inspector?.querySelectorAll('.variable-row[data-scope]:not([data-scope=""])') || [])
        .slice(0,128).map(el => [el.dataset.scope.slice(0,256), el.dataset.name.slice(0,256),
            (el.querySelector('.variable-value')?.textContent || '').slice(0,1024)]);
    const visit = window.__qtVisit();
    const dialog = document.querySelector('tw-dialog');
    const root = dialog || passage;
    const visible = el => el.checkVisibility({opacityProperty:true,visibilityProperty:true});
    const fields = Array.from(root.querySelectorAll('input:not([type]), input[type=text], textarea, select'))
        .filter(el => !el.disabled && visible(el));
    window.__qtFields = fields;
    const links = Array.from(root.querySelectorAll('tw-link, input[type=checkbox], button'))
        .filter(el => visible(el));
    window.__qtChoices = links;
    // innerText includes every option, including those the player never chose.
    const visibleText = root => {
        if (!visible(root)) return '';
        // innerText already skips display:none and preserves native spacing
        // across adjoining inline hooks. Only reconstruct text when it would
        // include diagnostics, other options or fully transparent content.
        if (!root.querySelector('select, tw-error, .harlowe-crash') &&
            !Array.from(root.querySelectorAll('*')).some(el =>
                el.checkVisibility({visibilityProperty:true}) && !visible(el))) return root.innerText;
        const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
        const parts = [];
        while (walker.nextNode()) {
            const text = walker.currentNode, el = text.parentElement;
            if (!el || el.closest('tw-error, .harlowe-crash, script, style')) {
                continue;
            }
            const option = el.closest('option');
            const box = option ? option.closest('select') : el;
            if ((!option || option.selected) && box && visible(box)) parts.push(text.data);
        }
        return parts.join(' ');
    };
    const variables = Object.create(null);
    for (const key of Object.keys(visit.variables).slice(0, 256)) {
        if (key.startsWith('TwineScript_')) continue;
        const value = visit.variables[key];
        if (['boolean', 'number'].includes(typeof value)) variables[key] = value;
        else if (typeof value === 'string') variables[key] = value.slice(0, 1024);
        else variables[key] = Array.isArray(value) ? 'Array (' + value.length + ')' :
            value instanceof Map ? 'Datamap (' + value.size + ')' :
            value instanceof Set ? 'Dataset (' + value.size + ')' : 'Harlowe value';
    }
    const prose = visibleText(root).trim().replace(/\s+/g, ' ');
    const choices = links.map(el => (visibleText(el) || (el.labels?.[0] && visibleText(el.labels[0])) || 'Checkbox').trim());
    return {
        truncated: prose.length > 131072 || choices.some(label => label.length > 1024),
        temporary, depth: visit.past, origin: performance.timeOrigin,
        fields: fields.map(el => ({
            label: (el.labels?.[0]?.innerText || el.placeholder || el.getAttribute('aria-label') || (el.options ? 'Choose' : 'Text')).slice(0,120),
            value: el.value.slice(0,16384), selected: el.selectedIndex ?? -1,
            options: Array.from(el.options || [], o => o.label.slice(0,256)),
            multiline: el.tagName === 'TEXTAREA'
        })),
        passage: visit.passage, variables, back: visit.past > 0,
        history: visit.history.slice(-128),
        errors: Array.from(document.querySelectorAll('tw-error, .harlowe-crash'))
            .filter(n => !n.closest('tw-debugger') && (!n.closest('tw-passage') || n.closest('tw-passage') === passage))
            .slice(0, 20).map(n => ({
                message: n.innerText.slice(0,2048),
                enclosing: (() => {
                    const title = n.parentElement?.closest('tw-expression[title]')?.title;
                    return title && title.length <= 4096 && title !== n.title ? title : '';
                })(),
                expression: n.matches('tw-error') && n.title.length <= 4096 ? n.title : ''
            })),
        links: links.map(el => Array.from(el.getClientRects(), r => [r.x + scrollX,r.y + scrollY,r.width,r.height])),
        choices: choices.map(label => label.slice(0,1024)),
        prose: prose.slice(0, 131072),
        height: Math.max(640, document.documentElement.scrollHeight)
    };
})()
