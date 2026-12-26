// Capas invisibles: un enlace a otro sitio que cubre la página, o que no se ve, para robar el clic.
// Se desactiva la capa y el siguiente clic llega a lo que hay debajo.
(() => {
  const outside = (a) => {
    try {
      const url = new URL(a.href);
      return /^https?:$/.test(url.protocol) && url.hostname !== location.hostname;
    } catch {
      return false;
    }
  };
  const invisible = (el) => {
    for (let e = el; e; e = e.parentElement) if (Number(getComputedStyle(e).opacity) < 0.05) return true;
    return false;
  };
  const empty = (a) =>
    !a.innerText.trim() && !a.querySelector('img, svg, video, canvas, picture') && getComputedStyle(a).backgroundImage === 'none';
  const trap = (a) => {
    const { width, height } = a.getBoundingClientRect();
    const big = width * height > innerWidth * innerHeight * 0.4;
    return outside(a) && ((big && empty(a)) || (width * height > 2500 && invisible(a)));
  };
  const check = (event) => {
    // Con el teclado o por código no hay capa que valga; de eso se ocupa el navegador.
    if (!event.isTrusted || (event.type === 'click' && !event.detail)) return;
    const a = event.composedPath().find((e) => e instanceof HTMLAnchorElement && e.href);
    if (!a || !trap(a)) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    if (event.type !== 'mousedown') a.style.setProperty('pointer-events', 'none', 'important');
  };
  for (const type of ['mousedown', 'click', 'auxclick']) addEventListener(type, check, true);
})();
