# Home Assistant blueprints for Rave

Automation blueprints that connect [Home Assistant](https://www.home-assistant.io) to Rave. Import
one with its button (it opens your Home Assistant through my.home-assistant.io), or copy the file
to `/config/blueprints/automation/rave/` and reload automations. Then create an automation from
it under Settings → Automations & scenes → Blueprints.

| Blueprint | What it does | Import |
|---|---|---|
| [Mail a filter rule sends](automation/rave/mail_rule.yaml) | Runs your actions when a Rave filter rule with *Notify a webhook* matches new mail, optionally only for one rule or when the sender or subject contains a word | [![Import](https://my.home-assistant.io/badges/blueprint_import.svg)](https://my.home-assistant.io/redirect/blueprint_import/?blueprint_url=https%3A%2F%2Fraw.githubusercontent.com%2Fhenrikekblad%2Frave%2Fdevelop%2Fdeploy%2Fhomeassistant%2Fblueprints%2Fautomation%2Frave%2Fmail_rule.yaml) |
| [Invoice mail to a to-do](automation/rave/invoice_todo.yaml) | Puts invoice mail a filter rule sends on a to-do list, due a number of days later | [![Import](https://my.home-assistant.io/badges/blueprint_import.svg)](https://my.home-assistant.io/redirect/blueprint_import/?blueprint_url=https%3A%2F%2Fraw.githubusercontent.com%2Fhenrikekblad%2Frave%2Fdevelop%2Fdeploy%2Fhomeassistant%2Fblueprints%2Fautomation%2Frave%2Finvoice_todo.yaml) |
| [Away mode during trips](automation/rave/trip_away.yaml) | Runs actions when a trip in a calendar starts, and again a while before it ends | [![Import](https://my.home-assistant.io/badges/blueprint_import.svg)](https://my.home-assistant.io/redirect/blueprint_import/?blueprint_url=https%3A%2F%2Fraw.githubusercontent.com%2Fhenrikekblad%2Frave%2Fdevelop%2Fdeploy%2Fhomeassistant%2Fblueprints%2Fautomation%2Frave%2Ftrip_away.yaml) |
| [Tell the family chat](automation/rave/family_chat.yaml) | Posts a message as you in a chat in Rave (a WhatsApp, Signal or Telegram group too) when something changes | [![Import](https://my.home-assistant.io/badges/blueprint_import.svg)](https://my.home-assistant.io/redirect/blueprint_import/?blueprint_url=https%3A%2F%2Fraw.githubusercontent.com%2Fhenrikekblad%2Frave%2Fdevelop%2Fdeploy%2Fhomeassistant%2Fblueprints%2Fautomation%2Frave%2Ffamily_chat.yaml) |

## Mail a filter rule sends, Invoice mail to a to-do

Both start from Rave's `message.filtered` webhook event ([Mail a filter rule sends
here](../../../docs/webhooks.md#mail-a-filter-rule-sends-here)). Home Assistant gets the rule's
name, the sender, the subject and the date, never the mail's text or attachments.

1. In Home Assistant, create the automation and give it a long random webhook id.
2. In Rave, Settings → Webhooks: add a hook with the address
   `http://<home assistant>:8123/api/webhook/<webhook id>` and tick **Mail a filter rule sends
   here**.
3. In Settings → Filters, give a rule (for example *subject contains invoice*) the action **Notify
   a webhook** and choose that hook.

Rave sends webhooks to an address on your own network only when its administrator lists it in
`WEBHOOK_ALLOWED_PRIVATE_HOSTS` ([Configuration](../../../docs/configuration.md)), e.g.
`homeassistant.internal:8123` or `192.168.1.0/24`. The automations accept the webhook only from your
own network (`local_only`), and Home Assistant does not check Rave's signature, so keep the id
secret.

**Mail a filter rule sends** runs any actions you choose. In them, `mail` is the whole event
(`mail.rule.name`, `mail.subject`, `mail.from_address`, ...), and `sender` and `subject` are ready
to use, e.g. a notification "{{ sender }}: {{ subject }}". Leave *Only for this Rave rule* and
*Sender or subject contains* empty to run for every rule that names the hook.

**Invoice mail to a to-do** adds "subject — sender" to the to-do list you choose (Local To-do or
another to-do integration that takes due dates), due
the given number of days after the mail arrived, and can run more actions, such as a notification.

## Away mode during trips

Works with any calendar entity; for a Rave calendar, add Home Assistant's
[CalDAV integration](https://www.home-assistant.io/integrations/caldav/) with an app password
([Calendar](../../../docs/calendar.md)). A trip is an event whose title contains one of the words
you give (by default *flight, hotel, train, trip, resa, flyg*). The *coming home* actions run the
given time before the event ends, written as a negative time: `-12:00:00` is twelve hours before.

Home Assistant looks 15 minutes ahead in the calendar and reads it again every 15 minutes, so an
event added less than 15 minutes before it starts may start without the actions.

## Tell the family chat

Posts through Rave's `POST /api/mcp/chat/send` ([AI agents](../../../docs/mcp.md#post-to-a-chat-room-from-an-automation)):
the message goes out from your own chat account in Rave, so a WhatsApp, Signal or Telegram group
bridged into Rave gets it from you, as if you had typed it. Home Assistant only needs to reach
Rave. Set it up once:

1. In Rave, **Settings → Apps & access → Give access → An AI agent**: untick everything and tick
   only **Send chat messages**. Rave asks for your password again. Copy the token.
2. In `secrets.yaml`:

   ```yaml
   rave_chat_token: "Bearer rave_…"
   ```

3. In `configuration.yaml`, then restart Home Assistant (the blueprint calls
   `rest_command.rave_chat_send`, so keep that name):

   ```yaml
   rest_command:
     rave_chat_send:
       url: "https://mail.example.com/api/mcp/chat/send"
       method: post
       headers:
         authorization: !secret rave_chat_token
       content_type: "application/json"
       payload: '{"room": {{ room | to_json }}, "text": {{ text | to_json }}}'
   ```

The chat is its id: open the chat in Rave, and the address ends in `#/chat/` and the id
(`!abc123%3Achat.example.com`). Paste the part after `#/chat/` as it is, or with `:` for `%3A`.
The message is Markdown, at most 4000 characters; Rave allows a token 10 chat messages a minute
and 100 a day, and lists each in the token's activity under Settings → Apps & access.

The message is text only. A REST command's body is made from a template, and a template cannot
read a file, so a camera snapshot cannot go with it. If you pick a camera, its snapshot is saved
in Home Assistant to look at under Media. The folder must be in `allowlist_external_dirs`; the
default `/media/rave` is (`/media` is allowed out of the box). Don't use `/config/www`, which
Home Assistant serves to anyone without signing in. Each automation keeps one picture there and
replaces it every time.

The same REST command works in any automation or script:

```yaml
action: rest_command.rave_chat_send
data:
  room: "!abc123:chat.example.com"
  text: "The washing machine is done"
```
