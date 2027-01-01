(async () => {
    const style = document.createElement('style');
    style.id = 'qt-player';
    style.textContent = '#ui-bar, #ui-overlay {display:none!important} #story {transition:none!important;margin:0!important;padding:12px!important} #passages {max-width:none!important} .passage {transition:none!important; opacity:1!important;overflow-wrap:anywhere}';
    if (!document.getElementById(style.id)) document.head.append(style);
    await document.fonts.ready;
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    const el = document.querySelector('.passage');
    const background = getComputedStyle(el).backgroundImage.match(/^url\("(data:image\/png;base64,[^"]+)"\)$/);
    if (background) {
        const image = new Image();
        image.src = background[1];
        await image.decode();
    }
    const text = el.cloneNode(true);
    text.querySelectorAll('a').forEach(link => link.remove());
    text.querySelectorAll('br').forEach(br => br.replaceWith('\n'));
    return {
        passage: SugarCube.State.passage,
        variables: SugarCube.State.variables,
        links: [...el.querySelectorAll('a')].map(a => [...a.getClientRects()].map(r => [r.x,r.y,r.width,r.height])),
        choices: [...el.querySelectorAll('a')].map(a => a.innerText.trim()),
        prose: text.textContent.trim().replace(/\s+/g, ' '),
        back: !document.querySelector('#history-backward').disabled,
        height: Math.ceil(el.getBoundingClientRect().bottom + 14)
    };
})()
