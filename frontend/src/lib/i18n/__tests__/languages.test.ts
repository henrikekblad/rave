import { afterEach, describe, expect, it, vi } from "vitest";
import { detectLocale, LANGUAGE_BOOT_SCRIPT } from "@/lib/i18n/languages";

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
});
