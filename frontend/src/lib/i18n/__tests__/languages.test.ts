import { afterEach, describe, expect, it, vi } from "vitest";
import { detectLocale, formatTagFor, LANGUAGE_BOOT_SCRIPT } from "@/lib/i18n/languages";

afterEach(() => {
  vi.restoreAllMocks();
  localStorage.clear();
  document.documentElement.removeAttribute("lang");
});

describe("a browser set to Chinese", () => {
  for (const tag of ["zh", "zh-CN", "zh-TW", "zh-HK", "zh-Hans-CN"]) {
    it(`gets Simplified Chinese for ${tag}, also before the first paint`, () => {
      expect(detectLocale([tag, "en-US"])).toBe("zh-Hans");

      vi.spyOn(navigator, "languages", "get").mockReturnValue([tag, "en-US"]);
      new Function(LANGUAGE_BOOT_SCRIPT)();
      expect(document.documentElement.lang).toBe("zh-Hans");
    });
  }

  for (const [tag, expected] of [
    ["zh-TW", "zh-Hans-TW"],
    ["zh-HK", "zh-Hans-HK"],
    ["zh-MO", "zh-Hans-MO"],
    ["zh-Hant-TW", "zh-Hans-TW"],
  ]) {
    it(`formats dates for ${tag} in its region's order with Simplified characters`, () => {
      const formatTag = formatTagFor("zh-Hans", [tag, "en-US"]);
      expect(formatTag).toBe(expected);
      expect(new Date(2026, 11, 3).toLocaleDateString(formatTag, { weekday: "short" })).toBe("周四");
    });
  }

  it("keeps a tag already in the shown script", () => {
    expect(formatTagFor("zh-Hans", ["zh-CN"])).toBe("zh-CN");
    expect(formatTagFor("zh-Hans", ["zh-SG"])).toBe("zh-SG");
    expect(formatTagFor("en", ["zh-TW", "en-GB"])).toBe("en-GB");
  });
});
