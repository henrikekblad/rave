import { describe, expect, it } from "vitest";
import { addressPattern, isServiceName, relayPerson, relayServiceFor, stripRelaySuffix } from "@/lib/relaySenders";

describe("known relay services", () => {
  it.each([
    ["notifications@github.com", "GitHub"],
    ["NoReply@GitHub.com", "GitHub"],
    ["gitlab@mg.gitlab.com", "GitLab"],
    ["gitlab@git.example.org", "GitLab"],
    ["jira@acme.atlassian.net", "Atlassian"],
    ["confluence@acme.atlassian.net", "Atlassian"],
    ["jira@am.atlassian.com", "Atlassian"],
    ["notifications-noreply@bitbucket.org", "Bitbucket"],
    ["notification@slack.com", "Slack"],
    ["comments-noreply@docs.google.com", "Google"],
    ["drive-shares-dm-noreply@google.com", "Google"],
    ["calendar-notification@google.com", "Google"],
    ["noreply@email.teams.microsoft.com", "Microsoft Teams"],
    ["no-reply@sharepointonline.com", "Microsoft Teams"],
    ["messages-noreply@linkedin.com", "LinkedIn"],
    ["invitations@linkedin.com", "LinkedIn"],
    ["notification@facebookmail.com", "Facebook"],
    ["notification+zj4abc@facebookmail.com", "Facebook"],
    ["notifications@discord.com", "Discord"],
    ["comments-abc123@email.figma.com", "Figma"],
    ["notify@mail.notion.so", "Notion"],
    ["do-not-reply@trello.com", "Trello"],
    ["no-reply@asana.com", "Asana"],
    ["notifications@linear.app", "Linear"],
  ])("%s is %s", (address, service) => {
    expect(relayServiceFor(address)?.name).toBe(service);
  });

  it.each(["anna@github.com", "jira@atlassian.net.evil.example", "notifications@github.com.evil.example", "support@slack.com", "", "not-an-address"])(
    "%s is not one",
    (address) => {
      expect(relayServiceFor(address)).toBeUndefined();
    },
  );

  it("patterns: * in the local part, *. for subdomains, * for any domain", () => {
    expect(addressPattern("jira@*.atlassian.net").test("jira@a.b.atlassian.net")).toBe(true);
    expect(addressPattern("jira@*.atlassian.net").test("jira@atlassian.net")).toBe(false);
    expect(addressPattern("notification*@facebookmail.com").test("notification@facebookmail.com")).toBe(true);
    expect(addressPattern("gitlab@*").test("gitlab@x.y")).toBe(true);
    expect(addressPattern("a.b@x.com").test("aXb@x.com")).toBe(false);
  });
});

describe("suffixes come off", () => {
  it.each([
    ["Derek Battams (via Google Docs)", "Derek Battams"],
    ["Derek Battams (Google Docs)", "Derek Battams"],
    ["Peter Meiser via LinkedIn", "Peter Meiser"],
    ["Peter Meiser (via LinkedIn)", "Peter Meiser"],
    ["'Anna Berg' via Friends", "Anna Berg"],
    ["Y. Vos [Jira]", "Y. Vos"],
    ["  Y. Vos  ", "Y. Vos"],
    ["GitHub", "GitHub"],
    ["dependabot[bot]", "dependabot[bot]"],
    ["(only brackets)", "(only brackets)"],
    ["Anna VIA Group", "Anna"],
    ["Anna   via x via y", "Anna"],
    ["\u212A\u212A via x", "\u212A\u212A"],
    ["İİİ Anna via X", "İİİ Anna"],
  ])("%s -> %s", (name, person) => {
    expect(stripRelaySuffix(name)).toBe(person);
  });

  it("clips long names and stays fast", () => {
    const started = performance.now();
    expect(stripRelaySuffix(`A${" ".repeat(50_000)}B`)).toBe("A");
    expect(stripRelaySuffix(`A${" ".repeat(50_000)}`)).toBe("A");
    expect(Array.from(stripRelaySuffix(`Anna${" (x)".repeat(20_000)}`)).length).toBeLessThanOrEqual(200);
    expect(stripRelaySuffix(`Anna${" via x".repeat(20_000)}`)).toBe("Anna");
    expect(stripRelaySuffix(`${"a".repeat(50_000)} via`)).toBe("a".repeat(200));
    expect(performance.now() - started).toBeLessThan(500);
  });
});

describe("the service's own mail keeps its logo", () => {
  const github = relayServiceFor("notifications@github.com");
  it.each(["GitHub", "github", "Git Hub", "github-actions[bot]", "dependabot[bot]", "Renovate Bot", "GitHub Actions", "The GitHub Team", "github.com", "notifications", "noreply", ""])(
    "%s",
    (name) => {
      expect(isServiceName(name, "notifications@github.com", github)).toBe(true);
    },
  );

  it("aliases count too", () => {
    const atlassian = relayServiceFor("jira@acme.atlassian.net");
    expect(isServiceName("Jira", "jira@acme.atlassian.net", atlassian)).toBe(true);
    expect(isServiceName("Jira Software", "jira@acme.atlassian.net", atlassian)).toBe(true);
    const google = relayServiceFor("calendar-notification@google.com");
    expect(isServiceName("Google Calendar", "calendar-notification@google.com", google)).toBe(true);
  });

  it("people are people", () => {
    expect(isServiceName("Derek Battams", "notifications@github.com", github)).toBe(false);
    expect(isServiceName("Y. Vos", "notifications@github.com", github)).toBe(false);
    expect(isServiceName("Anna Talbot", "notifications@github.com", github)).toBe(false);
  });
});

describe("relayPerson", () => {
  it("the person behind a known relay", () => {
    expect(relayPerson("Derek Battams", "notifications@github.com")).toBe("Derek Battams");
    expect(relayPerson("Derek Battams (via Google Docs)", "comments-noreply@docs.google.com")).toBe("Derek Battams");
    expect(relayPerson("Peter Meiser via LinkedIn", "messages-noreply@linkedin.com")).toBe("Peter Meiser");
  });

  it("nothing for the service itself or bots", () => {
    expect(relayPerson("GitHub", "notifications@github.com")).toBeUndefined();
    expect(relayPerson("github-actions[bot]", "notifications@github.com")).toBeUndefined();
    expect(relayPerson("LinkedIn", "invitations@linkedin.com")).toBeUndefined();
    expect(relayPerson("", "notifications@github.com")).toBeUndefined();
  });

  it("nothing for ordinary senders", () => {
    expect(relayPerson("Anna Berg", "anna@example.com")).toBeUndefined();
  });

  it("the server's relay addresses count too", () => {
    const extra = new Set(["updates@forum.example"]);
    expect(relayPerson("Anna Berg", "Updates@Forum.example", extra)).toBe("Anna Berg");
    expect(relayPerson("Forum", "updates@forum.example", extra)).toBeUndefined();
    expect(relayPerson("Forum Notifications", "updates@forum.example", extra)).toBeUndefined();
    expect(relayPerson("Anna Berg", "anna@example.com", extra)).toBeUndefined();
  });
});
