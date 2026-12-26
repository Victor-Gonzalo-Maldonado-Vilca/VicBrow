// Con dos dedos en el panel táctil la página solo debe subir y bajar.
(() => {
  if (window !== top) return;
  const sheet = (css) => {
    const s = new CSSStyleSheet();
    s.replaceSync(css);
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, s];
    return s;
  };
  // Sin rebote lateral ni gesto de volver atrás. Los carruseles y tablas se siguen moviendo.
  sheet('html, body { overscroll-behavior-x: none; }');

  // Muchas webs se pasan unos píxeles de ancho por descuido. Si sobra mucho es que la página
  // necesita moverse de lado, y se deja.
  const lock = sheet('');
  const check = () => {
    const root = document.documentElement;
    if (!root || !document.body) return;
    lock.replaceSync('');
    const extra = root.scrollWidth - root.clientWidth;
    if (extra < 1 || extra > root.clientWidth * 0.15) return;
    const styles = [getComputedStyle(root), getComputedStyle(document.body)];
    // Manda en la ventana el primero que no sea `visible`; tocar el otro rompería los menús fijos.
    const target = styles[0].overflowX === 'visible' && styles[1].overflowX !== 'visible' ? 'body' : 'html';
    lock.replaceSync(`${target} { overflow-x: hidden !important; }`);
    if (root.scrollLeft) root.scrollLeft = 0;
  };
  let timer;
  const later = () => {
    clearTimeout(timer);
    timer = setTimeout(check, 250);
  };
  document.addEventListener('DOMContentLoaded', check);
  addEventListener('load', later);
  addEventListener('resize', later);
  // Contenido que llega después: solo se mira si la página se ha movido de lado.
  addEventListener('scroll', () => document.documentElement.scrollLeft && later(), { passive: true });
})();
