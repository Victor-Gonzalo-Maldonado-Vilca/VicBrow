// Quita los anuncios de los datos que YouTube entrega a su reproductor, antes de que los lea.
// Si YouTube cambia estos nombres, los anuncios volverán a salir pero los vídeos seguirán funcionando.
(() => {
  if (!/(^|\.)youtube(-nocookie)?\.com$/.test(location.hostname)) return;
  const ADS = ['adPlacements', 'adSlots', 'playerAds', 'adBreakHeartbeatParams'];
  const clean = (data) => {
    for (const part of [data, data?.playerResponse, data?.response?.playerResponse]) {
      if (part && typeof part === 'object') for (const key of ADS) if (key in part) delete part[key];
    }
    return data;
  };

  const { parse } = JSON;
  JSON.parse = function (...args) {
    return clean(parse.apply(this, args));
  };
  const { json } = Response.prototype;
  Response.prototype.json = function (...args) {
    return json.apply(this, args).then(clean);
  };
  let initial;
  Object.defineProperty(window, 'ytInitialPlayerResponse', {
    configurable: true,
    get: () => initial,
    set: (value) => {
      initial = clean(value);
    },
  });
})();
