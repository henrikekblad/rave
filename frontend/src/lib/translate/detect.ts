/**
 * The language of a message, guessed in the browser (no request, nothing
 * sent anywhere), for the reading pane's offer to translate it.
 *
 * Small on purpose, and only for the languages Mozilla's models translate:
 * the script first (Hangul, kana, Han, Greek, Hebrew, Thai, the Indic
 * scripts each have one or two languages), then, for Latin, Cyrillic,
 * Arabic and Devanagari, the share of each language's most common words and
 * its telling letters. Null when the text is short or no language clearly
 * leads: then nothing is offered.
 */

/** Common words per language (Latin script), lower case. */
const LATIN: Record<string, string> = {
  en: "the and to of a in is that for it you with on this be are was have not as at your we by from or but can will all if has our do they my me an so what please would there been which their thank thanks regards",
  de: "der die und das ist nicht ich es sie zu den mit ein eine sich auf für von dem des wir auch ihr bitte nach wie aber oder noch wenn sind haben werden kann hier danke mit freundlichen grüßen",
  fr: "le la les de des et est un une que qui pas pour dans en du au vous nous je il elle ce sur avec mais ou sont merci bonjour cordialement votre plus être",
  es: "el la los las de del y que en un una es por con no se para su al lo como más pero sus le ya muy está gracias hola saludos usted también este esta",
  it: "il lo la gli le di del della e che è non per un una in con su sono ma come anche più questo questa grazie ciao cordiali saluti ho hai abbiamo",
  pt: "o a os as de do da dos das e que em um uma é não para com por se no na mais mas como você obrigado obrigada olá também está são isso muito",
  nl: "de het een en van is dat niet in op te met voor zijn je ik wij we maar ook als er aan bij om deze dit wordt worden hebben kunnen groeten bedankt",
  sv: "och att det är som en ett på för med inte jag har till av de om så kan vi men var den du hej tack vänliga hälsningar också eller från vara detta mycket",
  da: "og at det er som en et på for med ikke jeg har til af de om så kan vi men var den du hej tak venlig hilsen også eller fra være dette meget hvad efter nu",
  nb: "og at det er som en et på for med ikke jeg har til av de om så kan vi men var den du hei takk vennlig hilsen også eller fra være dette mye hva etter nå",
  fi: "ja on ei se että oli hän mutta kuin niin myös tai jos kun ovat olla minä sinä me te he tämä mitä kiitos terveisin ystävällisin hei voi",
  et: "ja on ei see et oli ta aga kui nii ka või siis olla mina sina meie teie nad see mis aitäh tervitades tere kas",
  pl: "i w nie na się z to że do jest jak ale o co od po tak za dla czy jestem są mnie było dziękuję pozdrawiam proszę oraz tylko który",
  cs: "a v se na je že to s z do jsem jako ale o pro by jsou nebo k tak už jeho děkuji dobrý den pozdravem prosím který také",
  sk: "a v sa na je že to s z do som ako ale o pre by sú alebo k tak už jeho ďakujem dobrý deň pozdravom prosím ktorý tiež",
  sl: "in v je se na da za ne so z pa to kot tudi bi ali po do sem hvala lep pozdrav prosim ki lahko",
  hr: "i u je se na da za ne su s a to kao što ili ali od do sam hvala lijep pozdrav molim koji može biti",
  bs: "i u je se na da za ne su s a to kao što ili ali od do sam hvala lijep pozdrav molim koji može biti",
  sr: "i u je se na da za ne su sa a to kao što ili ali od do sam hvala lep pozdrav molim koji može biti",
  hu: "a az és hogy nem is egy van meg de el ez csak már mint volt vagy köszönöm üdvözlettel kérem kell lesz ami ezt",
  ro: "și în de la cu nu este o un că pe pentru sunt se din mai dar ce mulțumesc salut cu stimă vă noi acest această",
  tr: "ve bir bu da de için ile ne çok ama daha gibi olarak var ben sen biz siz teşekkürler merhaba saygılarımla mı mi değil",
  az: "və bir bu da də üçün ilə nə çox amma daha kimi olaraq var mən sən biz siz təşəkkür salam hörmətlə deyil",
  lt: "ir yra kad ne su į iš o bet tai jis ji aš tu mes jūs buvo dėkoju ačiū pagarbiai labas kaip",
  lv: "un ir ka ne ar uz no bet tas viņš viņa es tu mēs jūs bija paldies ar cieņu sveiki kā arī",
  is: "og að er ekki það sem á í fyrir með en var ég þú við hann hún takk kveðja bestu um",
  ca: "i el la els les de que és en un una per amb no es del al més però també molt aquest aquesta gràcies hola salutacions",
  gl: "o a os as de do da e que é en un unha por con non se para máis pero tamén moi está grazas ola saúdos coa polo",
  eu: "eta da ez du bat ere baina dira zen egin dut naiz hau hori bere ondo eskerrik asko kaixo agur",
  sq: "dhe në të një për me që nuk është është janë nga si por ju ne unë faleminderit përshëndetje",
  id: "dan yang di ini itu dengan untuk tidak akan dari saya kami anda ada bisa sudah karena juga terima kasih salam tapi",
  ms: "dan yang di ini itu dengan untuk tidak akan dari saya kami anda ada boleh sudah kerana juga terima kasih salam tetapi ialah",
  tl: "ang ng sa na at mga ay hindi ko mo siya ako ikaw kami salamat po opo para kung",
  af: "die en van is in 'n dat nie te vir met op ek jy ons hulle was het dankie groete baie ook",
  vi: "và của là có không được cho trong một những này đã với các người cảm ơn chào bạn tôi",
};

/** Common words per language (Cyrillic script). */
const CYRILLIC: Record<string, string> = {
  ru: "и в не на что я с он как это по но вы все так его только было мы для спасибо здравствуйте уважением",
  uk: "і в не на що я з він як це та але ви всі так його тільки було ми для є дякую вітаю повагою",
  bg: "и в не на че аз с той как това да се по но вие за от е са благодаря здравейте поздрави",
  sr: "и у не на да је се са за од су то што али ми ви хвала поздрав",
  be: "і у не на што я з ён як гэта але вы мы для ці дзякуй вітаю",
};

/** Letters only one or a few languages use: each one seen counts as that many words. */
const LETTERS: [RegExp, string[]][] = [
  [/å/g, ["sv", "da", "nb"]],
  [/[æø]/g, ["da", "nb"]],
  [/[äö]/g, ["sv", "fi", "de", "et"]],
  [/ß/g, ["de"]],
  [/ü/g, ["de", "tr", "az", "hu", "et"]],
  [/ñ/g, ["es"]],
  [/[ãõ]/g, ["pt"]],
  [/[őű]/g, ["hu"]],
  [/[łśźżńąę]/g, ["pl"]],
  [/[řůě]/g, ["cs"]],
  [/[ľĺŕ]/g, ["sk"]],
  [/[ėįųū]/g, ["lt"]],
  [/[āēīķļņģ]/g, ["lv"]],
  [/[ðþ]/g, ["is"]],
  [/[ğış]/g, ["tr", "az"]],
  [/ə/g, ["az"]],
  [/[ăîșțşţ]/g, ["ro"]],
  [/[ćđ]/g, ["hr", "bs", "sr"]],
  [/[ơưđ]/g, ["vi"]],
  [/[\u1ea0-\u1ef9]/g, ["vi"]],
  [/ë/g, ["sq", "af", "nl"]],
  [/[ыэё]/g, ["ru"]],
  [/[їєґ]/g, ["uk"]],
  [/ў/g, ["be"]],
  [/[ђћџљњј]/g, ["sr"]],
];

const SCRIPTS: [RegExp, string][] = [
  [/[\u3040-\u30ff]/g, "kana"],
  [/[\uac00-\ud7af\u1100-\u11ff]/g, "hangul"],
  [/[\u4e00-\u9fff\u3400-\u4dbf]/g, "han"],
  [/[\u0370-\u03ff]/g, "greek"],
  [/[\u0590-\u05ff]/g, "hebrew"],
  [/[\u0600-\u06ff]/g, "arabic"],
  [/[\u0e00-\u0e7f]/g, "thai"],
  [/[\u0900-\u097f]/g, "devanagari"],
  [/[\u0980-\u09ff]/g, "bengali"],
  [/[\u0a80-\u0aff]/g, "gujarati"],
  [/[\u0b80-\u0bff]/g, "tamil"],
  [/[\u0c00-\u0c7f]/g, "telugu"],
  [/[\u0c80-\u0cff]/g, "kannada"],
  [/[\u0d00-\u0d7f]/g, "malayalam"],
  [/[\u0400-\u04ff]/g, "cyrillic"],
  [/[a-z\u00e0-\u00f6\u00f8-\u00ff\u0100-\u02af\u1e00-\u1eff]/gi, "latin"],
];

/** Scripts with a single language among Mozilla's models. */
const SCRIPT_LANGUAGE: Record<string, string> = {
  hangul: "ko",
  greek: "el",
  hebrew: "he",
  thai: "th",
  bengali: "bn",
  gujarati: "gu",
  tamil: "ta",
  telugu: "te",
  kannada: "kn",
  malayalam: "ml",
};

/** Characters written one way in simplified and another in traditional Chinese. */
const SIMPLIFIED = "们这个说时会来对过还发见经问间关进让给东车长开门马";
const TRADITIONAL = "們這個說時會來對過還發見經問間關進讓給東車長開門馬";

/** Fewer letters than this: no guess. */
const MIN_LETTERS = 20;

const lists = (table: Record<string, string>) =>
  Object.fromEntries(Object.entries(table).map(([lang, words]) => [lang, new Set(words.split(" "))]));
const LATIN_WORDS = lists(LATIN);
const CYRILLIC_WORDS = lists(CYRILLIC);

function count(text: string, re: RegExp): number {
  return text.match(re)?.length ?? 0;
}

/** The language whose words and letters are most common, if it clearly leads. */
function byWords(text: string, words: Record<string, Set<string>>): string | null {
  const tokens = text.split(/[^\p{L}']+/u).filter(Boolean);
  const scores: Record<string, number> = Object.fromEntries(Object.keys(words).map((l) => [l, 0]));
  for (const t of tokens) {
    for (const [lang, set] of Object.entries(words)) if (set.has(t)) scores[lang] += 1;
  }
  for (const [re, langs] of LETTERS) {
    const n = count(text, re);
    if (n) for (const l of langs) if (l in scores) scores[l] += n * (langs.length === 1 ? 1 : 0.5);
  }
  const ranked = Object.entries(scores).sort((a, b) => b[1] - a[1]);
  const [best, second] = ranked;
  if (!best || best[1] < 3 || best[1] < tokens.length * 0.08) return null;
  if (!second || second[1] <= best[1] * 0.9) return best[0];
  // Close languages (Danish and Norwegian, Spanish and Galician, Czech and
  // Slovak) share most of their common words: what only one of the two has decides.
  const [a, b] = [best[0], second[0]];
  let onlyA = 0;
  let onlyB = 0;
  for (const t of tokens) {
    const inA = words[a].has(t);
    const inB = words[b].has(t);
    if (inA && !inB) onlyA += 1;
    else if (inB && !inA) onlyB += 1;
  }
  for (const [re, langs] of LETTERS) {
    const n = count(text, re);
    if (langs.includes(a) && !langs.includes(b)) onlyA += n;
    else if (langs.includes(b) && !langs.includes(a)) onlyB += n;
  }
  if (onlyA !== onlyB) return onlyA > onlyB ? a : b;
  // Bosnian, Croatian and Serbian share their lists: any of them is translated alike.
  return ["bs", "hr", "sr"].includes(a) && ["bs", "hr", "sr"].includes(b) ? a : null;
}

function arabic(text: string): string {
  if (/[ۆۇېۈۋ]/.test(text)) return "ug";
  if (/[ےٹڈڑںہ]/.test(text)) return "ur";
  if (/[پچژگیک]/.test(text)) return "fa";
  return "ar";
}

function devanagari(text: string): string {
  const marathi = count(text, /(^|\s)(आहे|आणि|नाही|आहेत|त्या|मी|हे)(?=\s|$)/g);
  const hindi = count(text, /(^|\s)(है|और|के|में|की|नहीं|हैं|से|यह)(?=\s|$)/g);
  return marathi > hindi ? "mr" : "hi";
}

/** The language of `text` (a BCP 47 code as Mozilla's models name it), or null. */
export function detectLanguage(raw: string): string | null {
  const text = raw
    .toLowerCase()
    .replace(/https?:\/\/\S+|www\.\S+|\S+@\S+\.\S+/g, " ")
    .replace(/[0-9_]+/g, " ")
    .slice(0, 20_000);
  const counts = SCRIPTS.map(([re, name]) => [name, count(text, re)] as const);
  const letters = counts.reduce((n, [, c]) => n + c, 0);
  if (letters < MIN_LETTERS) return null;
  const by = Object.fromEntries(counts) as Record<string, number>;
  // Japanese mixes kana with Han; Chinese has no kana.
  if (by.kana > 0 && by.kana + by.han > letters * 0.3) return "ja";
  const [script, n] = [...counts].sort((a, b) => b[1] - a[1])[0];
  if (n < letters * 0.5) return null;
  if (script === "han") {
    const s = [...text].filter((c) => SIMPLIFIED.includes(c)).length;
    const t = [...text].filter((c) => TRADITIONAL.includes(c)).length;
    return t > s ? "zh-Hant" : "zh-Hans";
  }
  if (SCRIPT_LANGUAGE[script]) return SCRIPT_LANGUAGE[script];
  if (script === "arabic") return arabic(text);
  if (script === "devanagari") return devanagari(text);
  if (script === "cyrillic") return byWords(text, CYRILLIC_WORDS);
  if (script === "latin") return byWords(text, LATIN_WORDS);
  return null;
}

/**
 * The text of a message to guess its language from: the new text, without
 * the quoted messages below it when there is enough of it (a reply to you
 * quotes you, in your language).
 */
export function messageText(html: string | null, text: string | null): string {
  if (html && typeof DOMParser !== "undefined") {
    const doc = new DOMParser().parseFromString(html, "text/html");
    doc.querySelectorAll("style, script, head, code, pre").forEach((e) => e.remove());
    const all = doc.body?.textContent ?? "";
    doc.querySelectorAll("blockquote, .gmail_quote, #divRplyFwdMsg, #appendonsend ~ *").forEach((e) => e.remove());
    const fresh = doc.body?.textContent ?? "";
    return fresh.replace(/\s+/g, " ").trim().length >= 80 ? fresh : all;
  }
  const body = text ?? "";
  const fresh = body
    .split(/\r?\n/)
    .filter((l) => !/^\s*>/.test(l))
    .join("\n");
  return fresh.replace(/\s+/g, " ").trim().length >= 80 ? fresh : body;
}
