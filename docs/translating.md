# Translating Rave

Rave's interface texts are in one file per language, `frontend/src/messages/<code>.json`, read
with [use-intl](https://next-intl.dev/docs/environments/core-library) (the core of next-intl,
without its routing). English (`en.json`) is the source; the others are translations of it.
Messages use ICU MessageFormat (plurals, select).

## Converting a component

The pattern used so far (app shell, message list, reader, folder tree, Settings). Follow it for
the rest.

**In a component** — `useTranslations(namespace)`:

```tsx
import { useTranslations } from "@/lib/i18n";

export function FolderEmpty({ count }: { count: number }) {
  const t = useTranslations("mailList");
  const tc = useTranslations("common");          // shared words: Save, Cancel, Delete, ...
  return (
    <div aria-label={t("emptyFolder")}>
      {t("messageCount", { count })}             {/* "{count, plural, one {# message} other {# messages}}" */}
      <button>{tc("cancel")}</button>
    </div>
  );
}
```

- Every user-visible string: text, `aria-label`, `title`, `placeholder`, toasts, `confirm()`
  texts, empty and error states. Not console logs, not server error text passed through as
  `{error}`, not brand or protocol names (Rave, Google, PGP, IMAP, Sieve).
- A key missing from `en.json` or misspelt fails `tsc` (typed keys, `src/types/use-intl.d.ts`).
- Calling `useTranslations` also makes the component re-render when the language changes. A
  memoized component (e.g. `MessageListItem`) must call it itself.
- Rich text: `t.rich("hint", { code: (c) => <code>{c}</code> })` with `<code>…</code>` in the message.
- Literal braces in a message are quoted: `"Use '{first_name}' for the first name"`.

**Outside React** (hooks' toasts, helpers in `lib/`) — `translate(namespace)`, called when the text
is needed (not at module load), so it follows the current language:

```ts
import { translate } from "@/lib/i18n";

toast.success(translate("mailList")("movedToTrash"));
```

**Dates, times, numbers, sizes** — `@/lib/i18n/format`: `formatListDate`, `formatTime`,
`formatDate`, `formatDateTime`, `formatRelative` ("5 minutes ago", "Yesterday"), `formatDayLabel`
("Today"/"Yesterday"/"Tomorrow"/date), `formatNumber`, `formatFileSize`; for the calendar
`formatCalendarDate(date, style)` ("December 2026", "fre 4 dec."), `formatDateRange` ("4–6 dec."),
`formatWeekday`, `formatClock`, `formatList` ("måndag och onsdag") and `capitalizeFirst` (Swedish
month and weekday names are lower case; a heading starts with a capital). For other date and time formatting, pass
`appLocale()` (`@/lib/dateLocale`) to `toLocaleDateString` or `Intl.DateTimeFormat`. It follows
the language and the date format setting (ISO keeps the language's month names: `en-SE`, `sv-SE`).
Numbers and file sizes use the formatting locale for the displayed language regardless of the date setting.

**Server errors** — a failed request (`lib/api.ts`) throws an `ApiRequestError` whose `message`
is already in the language shown: the server's error body has a stable `code` (and sometimes a
`detail`, e.g. the mail server's reply) beside its English `message`, and `lib/apiErrors.ts` maps
known codes to `errors.server.<key>` (`{detail}` filled in); other codes show the English message.
So `toast.error(err.message)` needs nothing more. To translate another error, give it a code in
`backend/crates/core/src/error.rs` (`error::codes`, `AppError::…(msg).with_code(codes::X)`, `.with_detail(…)`),
then add the code to `SERVER_ERROR_KEYS` and its text to `errors.server`. `errorMessage(err)` also
turns a request that never got an answer into "Could not reach the server".

**Special folders** — `formatFolderName(name)` (FolderTree) gives Inbox/Sent/Drafts/... (and
Rave's own Snoozed folder, the one `GET /api/snooze` reports) in the language shown; other IMAP
folder names are shown as the server has them.

**Tests** — every `render`/`renderHook` from `@testing-library/react` already has the provider
(English): `src/test/setup.ts` wraps it around the test's own wrapper, so existing tests need no
change. For another language:

```tsx
import { renderWithIntl, setTestLocale } from "@/test/intl";

renderWithIntl(<NavRail />, { locale: "sv" });
expect(screen.getByLabelText("Inställningar")).toBeTruthy();

setTestLocale("sv");               // for plain functions (translate, format helpers); reset after each test
```

Note: jest-dom matchers (`toBeInTheDocument`) are not registered; use `toBeTruthy()` etc.

## Files and keys

- `frontend/src/messages/en.json` — the source. `sv.json` — Swedish.
- Top-level namespaces by area: `common` (Save, Cancel, Delete, ...), `time` (Today, Yesterday,
  durations), `folders` (special folders), `nav`, `shell`, `commandPalette`, `shortcuts`,
  `folderTree`, `accounts`, `errors`, `mailList`, `bulk`, `snooze`, `tags`, `moveTo`, `swipe`,
  `reader`, `invite`, `notifications`, `language`, `settings.<tab>` (plus `settings.tabs`,
  `settings.groups`, `settings.panel`, `settings.index`), `compose`, `search`, `calendar`
  (with `calendar.recurrence`: a repeat rule in words, `lib/recurrence.ts`), `contacts`, `auth`
  (login page, Add account), `errors.server` (server error codes). Everything is translated.
- Keys are camelCase; nest by component or section where a namespace gets big
  (`reader.actions.reply`). One message per sentence; don't build sentences from pieces.
- Put a word in `common`/`time` only when it really is generic; otherwise in the area's namespace,
  so the same English word can be translated differently by context.
- The settings search (`lib/settingsRegistry.ts`) takes its labels, descriptions and keywords from
  `settings.index.<key>`; keywords are a comma-separated list. Search matches the language shown and
  English, ignoring accents. Keep the labels the same as the rows in the tabs.

## ICU plurals and select

```json
"messageCount": "{count, plural, one {# message} other {# messages}}",
"selected": "{count, plural, =0 {Nothing selected} one {# selected} other {# selected}}",
"to": "To: {recipient}{extra, plural, =0 {} other { +# more}}",
"theme": "{mode, select, dark {Dark} light {Light} other {System}}"
```

`#` is the number formatted for the language. Swedish has the same `one`/`other` categories as
English; other languages may need more (`few`, `many`; see the
[CLDR plural rules](https://www.unicode.org/cldr/charts/latest/supplemental/language_plural_rules.html)).
Every plural and select needs an `other` case.

## Adding a language

1. Copy `en.json` to `<code>.json` (e.g. `de.json`) and translate the values. Keep the keys and the
   `{placeholders}`.
2. `frontend/src/lib/i18n/languages.ts`: add the code to `LOCALES` and an entry to `LANGUAGES`
   (its own name, the default formatting locale, and a locale for the ISO date format; check that
   `new Date().toLocaleString("<tag>")` gives ISO-style dates for the latter).
3. `frontend/src/lib/i18n/messages.ts`: add a loader (`de: () => import("@/messages/de.json")`).
4. `backend/crates/db/src/display_preferences.rs`: add the code to `LANGUAGES` (the server rejects others).
5. When the code is not the browser's plain two-letter one (`zh-Hans`: browsers ask for `zh-CN`,
   `zh-TW`, ...), map that to it in `LOCALE_ALIASES` in `languages.ts` and in `from_accept_language`
   in `backend/src/ocr/langs.rs`.
6. The Android app's own screens and notifications: copy `android/app/src/main/res/values/strings.xml`
   to `values-<code>/` and translate it, and add the code to `localeFilters` in
   `android/app/build.gradle.kts`. A code with a script uses Android's BCP 47 form in both places:
   `values-b+zh+Hans/` and `b+zh+Hans`. Android does not fall back from one script to another, so
   the build also packages the Simplified strings as `b+zh+Hant` (`traditionalChineseFallback` in the
   same file); a Traditional Chinese translation replaces that task.

7. The server's texts: copy `backend/crates/push/src/push_text/en.json` (pushes) and
   `backend/crates/calendar-app/src/mail_text/en.json` (the mails to bookers and the people in a
   meeting poll, with the language's weekday and month names and date order under `date.*`) to
   `<code>.json` next to them, add them to each catalog list (`CATALOGS` in their `mod.rs`) and the
   code to `LANGS` in `backend/crates/core/src/lang.rs`. Their tests fail on a missing key or a
   placeholder that differs from English.

The language then appears in Settings → Appearance → Language, and "Automatic" picks it for browsers
that ask for it.

## Checking

```sh
cd frontend
npx vitest run src/messages   # every language has exactly en.json's keys, valid ICU, same placeholders
npx tsc --noEmit              # every key used in the code exists
```

The test fails on a missing or extra key, a message that does not parse, or a translation whose
placeholders differ from English, so a missing translation fails CI.

## How the language is chosen

The setting is `display_preferences.language`: `auto` (the default), `en` or `sv`. `auto` takes the
first of the browser's languages (`navigator.languages`) that Rave has, else English. The setting is
saved with the account and remembered on the device (`localStorage` `rav-language`), so a reload
sets `<html lang>` before the first paint and loads only that language's messages (English is in
the main bundle as the fallback; a missing key shows the English text). A change in Settings
applies at once, without a reload.
