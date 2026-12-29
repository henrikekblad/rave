"use client";

import { useTranslations } from "@/lib/i18n";
import { fieldLabelClass, inputClass } from "../SettingsUi";

/** A JMAP account's sign-in as typed. */
export interface JmapState {
  /** The server (mail.example.com) or its session URL. */
  url: string;
  auth: "token" | "password";
  username: string;
  /** The API token or the password. */
  password: string;
}

/** A JMAP server's address, how to sign in (an API token or the password), the username and the secret. */
export function JmapFields({
  value,
  onChange,
  idPrefix,
  passwordPlaceholder,
}: {
  value: JmapState;
  onChange: (patch: Partial<JmapState>) => void;
  idPrefix: string;
  passwordPlaceholder?: string;
}) {
  const t = useTranslations("settings.accounts.jmap");
  const to = useTranslations("settings.otherAccounts");
  const token = value.auth === "token";
  return (
    <div className="grid gap-4 sm:grid-cols-2" data-testid="jmap-fields">
      <div className="sm:col-span-2">
        <label htmlFor={`${idPrefix}-jmap-url`} className={fieldLabelClass}>{t("server")}</label>
        <input
          id={`${idPrefix}-jmap-url`}
          autoComplete="off"
          inputMode="url"
          value={value.url}
          onChange={(e) => onChange({ url: e.target.value })}
          className={inputClass}
          placeholder="mail.example.com"
        />
        <p className="mt-1 text-xs text-muted-foreground">{t("serverHint")}</p>
      </div>
      <fieldset className="sm:col-span-2">
        <legend className={fieldLabelClass}>{t("signIn")}</legend>
        <div className="flex flex-wrap gap-4 text-sm">
          {(["token", "password"] as const).map((auth) => (
            <label key={auth} className="flex items-center gap-2">
              <input type="radio" name={`${idPrefix}-jmap-auth`} value={auth} checked={value.auth === auth} onChange={() => onChange({ auth })} />
              {auth === "token" ? t("token") : to("password")}
            </label>
          ))}
        </div>
      </fieldset>
      <div>
        <label htmlFor={`${idPrefix}-jmap-username`} className={fieldLabelClass}>{to("username")}</label>
        <input id={`${idPrefix}-jmap-username`} autoComplete="off" value={value.username} onChange={(e) => onChange({ username: e.target.value })} className={inputClass} />
      </div>
      <div>
        <label htmlFor={`${idPrefix}-jmap-secret`} className={fieldLabelClass}>{token ? t("token") : to("password")}</label>
        <input
          id={`${idPrefix}-jmap-secret`}
          type="password"
          autoComplete="new-password"
          value={value.password}
          onChange={(e) => onChange({ password: e.target.value })}
          className={inputClass}
          placeholder={passwordPlaceholder}
        />
      </div>
      <p className="text-xs text-muted-foreground sm:col-span-2">{token ? t("tokenHint") : to("passwordHint")}</p>
    </div>
  );
}
