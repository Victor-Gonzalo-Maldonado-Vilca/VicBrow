(() => {
  const main = document.querySelector('main, [role="main"], article');
  const body = document.body;
  if (!body) return { url: location.href, title: document.title, text: '', links: [] };
  let root = main && main.innerText.length > 500 ? main : body;
  const text = root.innerText.replace(/[ \t\u00a0]+/g, ' ').replace(/\s*\n\s*\n\s*/g, '\n\n').trim();
  const seen = new Set();
  const links = [];
  for (const a of root.querySelectorAll('a[href]')) {
    const url = a.href;
    const label = a.innerText.replace(/\s+/g, ' ').trim().slice(0, 100);
    if (!label || !/^https?:/.test(url) || url.length > 2000 || seen.has(url)) continue;
    if (url.split('#')[0] === location.href.split('#')[0]) continue;
    seen.add(url);
    links.push([label, url]);
    if (links.length === 100) break;
  }
  return { url: location.href, title: document.title, text, links };
})()
