// Oculta los contenedores de anuncios más comunes, que quedan vacíos al bloquear su contenido.
(() => {
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(`
    ins.adsbygoogle, [id^="google_ads_iframe"], [id^="div-gpt-ad"], [data-google-query-id],
    [id^="taboola-"], .trc_related_container, .OUTBRAIN, [id^="outbrain_widget"],
    [data-aa-adunit], [data-ad-slot][data-ad-client], amp-ad, amp-embed[type="taboola"],
    .ad-container, .ad-wrapper, .ad-slot, .ad-slot-node, .dfpAd, .sticky-navbar-ad-container,
    [class^="content_gpt_"], [id^="gpt_"],
    ytd-ad-slot-renderer, ytd-rich-item-renderer:has(ytd-ad-slot-renderer), ytd-in-feed-ad-layout-renderer,
    #masthead-ad, ytd-player-legacy-desktop-watch-ads-renderer,
    iframe[src*="doubleclick.net"], iframe[src*="googlesyndication.com"], iframe[src*="amazon-adsystem.com"]
    { display: none !important; }`);
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
})();
