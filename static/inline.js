// @ts-check
/** @type {{[key: string]: {[id: string]: string}}} */
const storage = JSON.parse(window.localStorage.getItem("names") ?? "{}");

/** @type (key: string, ids: Set<string>) => Promise<Record<string, string>> */
const getFromXivapi = async (key, ids) => {
  /** @type Record<string, string> */
  const output = {};

  const thisStorage = storage[key] ?? {};

  Object.entries(thisStorage).forEach(([k,v]) => {
    if (ids.has(k)) {
      output[k] = v;
      ids.delete(k);
    }
  });

  if (ids.size == 0)
  {
    console.log("nothing to fetch, all cached");
    return output;
  }

  switch(key) {
    case "cfc":
      /** @type {{schema: string, version: string, rows: {row_id: number, fields: {Name: string}}[]}} */
      const r1 = await (await fetch(`https://v2.xivapi.com/api/sheet/ContentFinderCondition?rows=${Array.from(ids).join(",")}&fields=Name&limit=${ids.size}`)).json();
      r1.rows.forEach(r => {
        output[r.row_id] = r.fields.Name;
      });
      break;
    case "tt":
      /** @type {{schema: string, version: string, rows: {row_id: number, fields: {PlaceName: {fields: {Name: string}}}}[]}} */
      const r2 = await (await fetch(`https://v2.xivapi.com/api/sheet/TerritoryType?rows=${Array.from(ids).join(",")}&fields=PlaceName&limit=${ids.size}`)).json();
      r2.rows.forEach(r => {
        output[r.row_id] = r.fields.PlaceName.fields.Name;
      })
      break;
    case "nameid":
      /** @type {{schema: string, version: string, rows: {row_id: number, fields: {Singular: string}}[]}} */
      const r3 = await (await fetch(`https://v2.xivapi.com/api/sheet/BNpcName?rows=${Array.from(ids).join(",")}&fields=Singular&limit=${ids.size}`)).json();
      r3.rows.forEach(r => {
        output[r.row_id] = r.fields.Singular;
      })
      break;
    default:
      throw new Error(`Unknown field type ${key}`);
  }

  storage[key] = {...thisStorage, ...output};

  window.localStorage.setItem("names", JSON.stringify(storage));

  return output;
};

/** @type {{[key: string]: {[id: string]: { el: Element, value: string }[]}}} */
const nodes = {};

document.querySelectorAll("[data-field]").forEach((el, key, parent) => {
  var field = el.getAttribute("data-field");
  if (field == null)
    return;
  var id = el.getAttribute("data-value");
  if (id == null)
    return;

  nodes[field] ??= {};
  nodes[field][id] ??= [];

  nodes[field][id].push({ el, value:"" });
});

(async () => {
  await Promise.all(Object.entries(nodes).map(async ([k,v]) => {
    const resolved = await getFromXivapi(k, new Set(Object.keys(v)));

    Object.entries(v).forEach(([kk,vv]) => {
      vv.forEach(vvv => {
        vvv.el.textContent = `${vvv.el.textContent} (${resolved[kk]})`;
      })
    })
  }));
})();
