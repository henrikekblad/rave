import { describe, expect, it } from "vitest";
import { detectLanguage, messageText } from "../detect";

const SAMPLES: Record<string, string> = {
  en: "Hi Bob, thank you for the update. I will send you the report by Friday, and we can talk about the plan next week if that works for you.",
  de: "Hallo Anna, ich habe die Unterlagen für das Treffen nicht bekommen. Kannst du sie mir bitte noch einmal schicken? Mit freundlichen Grüßen, Bob",
  sv: "Hej Anna, tack för att du skickade papperen. Jag har läst dem och det ser bra ut, men vi behöver prata om budgeten innan mötet på fredag.",
  da: "Hej Anna, tak fordi du sendte papirerne. Jeg har læst dem, og det ser godt ud, men vi skal tale om budgettet før mødet på fredag. Hvad synes du?",
  nb: "Hei Anna, takk for at du sendte papirene. Jeg har lest dem, og det ser bra ut, men vi må snakke om budsjettet før møtet på fredag. Hva tenker du?",
  fr: "Bonjour Marie, merci pour votre message. Je vous envoie le document demain et nous pourrons en parler avec toute l'équipe la semaine prochaine.",
  es: "Hola Marta, gracias por tu mensaje. Te envío el documento mañana y podemos hablar con todo el equipo la semana que viene, si te parece bien.",
  ru: "Здравствуйте, Иван! Спасибо за ваше письмо. Я отправлю вам документ завтра, и мы сможем обсудить его на следующей неделе.",
  uk: "Доброго дня, Олено! Дякую за ваш лист. Я надішлю вам документ завтра, і ми зможемо обговорити його наступного тижня.",
  "zh-Hans": "你好，我们这个周末要开会，请你准时来参加，会议的时间和地点我会再发给你。谢谢！",
  "zh-Hant": "你好，我們這個週末要開會，請你準時來參加，會議的時間和地點我會再發給你。謝謝！",
  ja: "こんにちは、来週の会議の資料をお送りします。ご確認のほど、よろしくお願いいたします。",
  ko: "안녕하세요, 다음 주 회의 자료를 보내드립니다. 확인 부탁드립니다. 감사합니다.",
  el: "Γεια σου Μαρία, ευχαριστώ για το μήνυμά σου. Θα σου στείλω το έγγραφο αύριο.",
  hi: "नमस्ते राहुल, आपके संदेश के लिए धन्यवाद। मैं कल आपको दस्तावेज़ भेजूँगा और हम अगले सप्ताह इस पर बात कर सकते हैं।",
};

describe("detectLanguage", () => {
  for (const [lang, text] of Object.entries(SAMPLES)) {
    it(`finds ${lang}`, () => {
      expect(detectLanguage(text)).toBe(lang);
    });
  }

  it("makes no guess for short or unclear text", () => {
    expect(detectLanguage("OK")).toBeNull();
    expect(detectLanguage("Thanks!")).toBeNull();
    expect(detectLanguage("asdf qwer zxcv uiop hjkl bnm asdfgh qwerty zxcvbn")).toBeNull();
    expect(detectLanguage("https://example.com/a/very/long/link/that/has/no/words/at/all alice@example.com 12345 67890")).toBeNull();
  });
});

describe("messageText", () => {
  it("leaves out the quoted message when there is enough new text", () => {
    const html = `<p>${SAMPLES.de}</p><blockquote>${SAMPLES.en}</blockquote>`;
    expect(detectLanguage(messageText(html, null))).toBe("de");
    const text = `${SAMPLES.de}\n\n> ${SAMPLES.en}\n> ${SAMPLES.en}\n> ${SAMPLES.en}`;
    expect(detectLanguage(messageText(null, text))).toBe("de");
  });

  it("keeps the quote when the new text is only a line", () => {
    const text = `Ok!\n\n> ${SAMPLES.fr}`;
    expect(detectLanguage(messageText(null, text))).toBe("fr");
  });

  it("reads no styles or code", () => {
    const html = `<style>.a { color: red }</style><pre>const x = 1;</pre><p>${SAMPLES.sv}</p>`;
    expect(messageText(html, null)).not.toContain("color");
    expect(detectLanguage(messageText(html, null))).toBe("sv");
  });
});
