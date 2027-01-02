# Calendar

Rave has a calendar next to the mail, in the same window and on the phone. It shows Rave's own
events together with the calendars of your connected Google and Microsoft (Outlook.com,
Microsoft 365) accounts, your calendar & contacts (CalDAV) accounts
(Nextcloud, iCloud, Fastmail, Radicale, Baïkal...) and the calendars you subscribe to, so one view
holds everything.

<p align="center">
  <img src="screenshots/desktop-calendar-week.webp" alt="The calendar's week view on the desktop" width="73%">
  <img src="screenshots/phone-calendar.webp" alt="The calendar on a phone: three days at a time" width="22%">
</p>

## What it does

- **Month, week and day views**, with week numbers if you want them and stickers on days
  (birthdays, holidays).
- **Side panel** on wide screens: mini months (as many as fit the height, usually two or three)
  beside the calendar, with week numbers if you show them, the days the calendar shows marked,
  today circled and days with events in bold. Click a day to go to it, a week number to see that
  week; the arrows above the months page them. Below the months are *Calendars* (see
  [Showing and hiding calendars](#showing-and-hiding-calendars)) and *Happening soon* (see
  [Bookings found in mail](#bookings-found-in-mail)); *Happening soon* comes first while it
  has bookings. A click on either heading folds that list (the folded heading says how many
  calendars are hidden or bookings are coming), kept with your account. The panel button at the left of the toolbar
  hides and shows it; the choice is saved with your account. While it is hidden, the toolbar's
  *Calendars* and *Happening soon* buttons have the same lists. Phones and narrow windows don't
  have the panel; the ☰ drawer has the lists there.
- **Compact month view**: Settings → Calendars → *Month view* → *Compact* gives the month view
  smaller text (9 px instead of 10), event rows without padding and a smaller time, so a phone
  shows at least three events a day, and more of each title, before *+N more*. How many fit is
  worked out from the height of the day, so a taller screen shows more. The choice is kept on
  each device (compact on the phone, comfortable on the desktop); week and day views don't change.
- **Rave's own calendars**: events stored on your Rave server, in one calendar or several of your
  own (Family, Work…, see [Your own calendars](#your-own-calendars)), with recurrence (daily, weekly,
  monthly, yearly and the usual rules), all-day events, location, a meeting link and a description.
  Repeating events can be created and changed one occurrence at a time, from one occurrence on, or
  all at once, in Rave's own calendar and in Google calendars alike. See
  [Repeating events](#repeating-events).
- **Google calendars** from one or more Google accounts, shown side by side with their own colours.
  Events can be created, changed and deleted from Rave and are written back to Google. Turning a
  calendar off takes it out of Rave without touching it in Google. Setting up the Google connection:
  [Google calendars](#google-calendars).
- **Invitations in mail**: an invitation shows as a card with *Accept*, *Maybe* and *Decline*; the
  answer goes back to the organizer and the event lands in your calendar.
- **Invitations you send**: guests of an event in Rave's own calendars (and in CalDAV calendars
  whose server does not send invitations) get the invitation, its changes and its cancellation by
  mail from your address, and their answers show in the event. See [Invitations](#invitations).
- **Tasks with a due date** show on their day, with a checkbox to tick them. A list can be left out
  of the calendar under Settings → Calendars → *Tasks in the calendar*, or with *Show in calendar*
  in the list's settings in Tasks (see [Tasks](tasks.md#lists)).
- **Reminders** arrive as notifications in the browser, the installed app and the Android app, for
  Rave's own events and for Google events alike (see [Browser, PWA and Android app](apps.md)).
  Settings → Notifications → *Calendar and tasks* turns them on or off for every device; they
  come also during *Do not disturb*, as they are set for that time. Settings → Calendars has a row
  leading there.
- **Calendar & contacts accounts** (CalDAV/CardDAV: Nextcloud, iCloud, Fastmail, Radicale, Baïkal
  and other servers): the account's calendars shown next to the others and kept in sync every 15
  minutes unless you choose otherwise. Events in calendars the server lets you change are created,
  edited and deleted from Rave too (two-way); its address books can sync with your contacts, also
  two-way. See [Calendar & contacts accounts](#calendar--contacts-accounts-caldavcarddav-nextcloud-icloud-fastmail-radicale).
- **Outlook.com and Microsoft 365 calendars** of a connected Microsoft account, two-way, with
  Teams links, invitation answers and Outlook's reminders. See
  [Outlook.com and Microsoft 365 calendars](#outlookcom-and-microsoft-365-calendars).
- **Calendar subscriptions**: a calendar at a web address (`.ics` or `webcal://`) shown read-only
  next to the others: holidays, sports fixtures, school schedules, another calendar's "secret
  address in iCal format" (Google, Outlook, Proton). Rave fetches it on a schedule (every 6 hours
  unless you choose otherwise, from hourly to weekly) and asks the server only for what changed.
  See [Subscribing to a calendar](#subscribing-to-a-calendar).
- **Import** an `.ics` file (an export from another calendar, a booking confirmation) into one of
  Rave's own calendars: Settings → Import & export → *Calendar file (.ics)*. A repeating event
  keeps its extra and removed dates and the occurrences changed on their own. Events already
  there (imported before, or put into that calendar by a calendar app) are skipped. Very large or hostile files are capped (2 MB, 5,000 events) so an import cannot
  overload the server.
- **Meeting templates** for events you create often.
- **Drag events to move them**, and their top or bottom edge to change when they start or end.
  See [Moving and resizing events](#moving-and-resizing-events).
- A dot on the Calendar icon (the left rail, the phone's bottom bar) while a meeting is in
  progress (filled) or starts within 15 minutes (a ring); its tooltip names the meeting. All-day,
  cancelled and declined events don't count. Right-click or long-press the icon to open the
  meeting, or join it when it has a meeting link.

## Showing and hiding calendars

There are two levels:

- **Off in Settings** (the checkbox or switch at the calendar in Settings → My account →
  **Accounts**, or under *Tasks in the calendar* in Settings → Calendars for task lists): the
  calendar is not in Rave at all. Its events are not in the calendar views, the *Calendars* list
  below, search (the calendar's and *Search everything*), reminders, the meeting dot on the Calendar
  icon or what agents see through the MCP server, and it is not offered as a calendar for new events.
  What happens to its copy: a Google calendar's events are removed from Rave and no longer synced
  (turning it on fetches them again); a CalDAV or Microsoft calendar is no longer synced, its last
  copy kept hidden and brought up to date as soon as it is on again; a subscription keeps being
  refreshed on its schedule, but a failing refresh no longer shows in the calendar's warning bar.
  Rave's own calendars cannot be turned off. A Google account's *Calendar* switch on its card in
  Settings → Accounts turns all its calendars off at once without disconnecting the account, with
  the choice to keep their events in a calendar of your own (see
  [Google: tasks, contacts and Drive](other-accounts.md#google-tasks-contacts-and-drive)).
- **Hidden for now** with **Calendars** in the calendar's side panel or, while it is hidden, its
  toolbar (on phones and narrow windows: in the ☰ drawer). It lists the calendars that are on, grouped as *My calendars* (Rave's own), each
  Google, CalDAV and Microsoft account, *Subscriptions* and *Tasks* (the task lists shown in the
  calendar), each with its colour and a checkbox; each of your own calendars has a row of its own. A click hides or shows that calendar's events at
  once. ⋯ → *Show only this* hides all the others; *Show all* at the bottom brings them back. The
  choice is saved with your account, so your other devices show the same. Hiding is a view choice
  only: the calendar keeps syncing, its events are still found by search, its reminders still
  come and agents still see it. An event that is in two calendars (the same meeting in two Google
  accounts, say) stays shown while one of them is.

## Your own calendars

Everyone starts with one calendar on the Rave server, shown as *Rave* until you name it; your
events from before there could be several are in it. You can add more (up to 50) for family,
work or a club, each with a name and a colour:

- **New calendar** under *My calendars* in **Calendars** (the calendar's toolbar) makes one.
- ⋯ at a calendar → **Rename or recolour…** changes its name and colour. Events that have no
  colour of their own follow their calendar's colour, so recolouring a calendar recolours them;
  an event you gave another colour keeps it.
- ⋯ → **Use for new events** makes it the calendar new events go into unless you choose another.
  That calendar cannot be deleted.
- ⋯ → **Delete calendar…** asks first and says how many events go with it: the events are deleted
  together with the calendar, at once and for good (there is no trash for them). Make another
  calendar the one for new events first if you want to delete the current one.

With more than one calendar, the new-event form has a **Calendar** choice (next to your Google,
CalDAV and Microsoft calendars, if any), and an event of one of your calendars can be moved to
another from its edit form; a repeating event moves with all its occurrences. Changes show at once
on your other open devices. An `.ics` import (`POST /api/calendar/events/import-ics`) goes into the
calendar new events go into, or into the one named with `?calendar=<id>`. Agents (MCP) see which
calendar each event is in (`rave` for the one new events go into, `rave:<id>` for the others) and
can create events in any of them.

Answering a meeting invitation in a mail (*Going?* on the invitation card) keeps an accepted meeting
in your calendar: with more than one calendar, a choice next to the answers says which one (an
updated invitation stays where you had it unless you choose another). *Add to calendar* under an
`.ics` attachment has the same choice, which also offers the calendars others share with you with
*Can edit*.

## Sharing your calendars

Each of your own calendars can be shared with other users of the same Rave server; the events stay
in your calendar, nothing is copied.

- ⋯ at the calendar in **Calendars** → **Share…** opens its members. Start typing in *Share with*:
  people you already share calendars or files with and your own contacts are
  suggested, or type the whole login (Rave does not list its users to you; a login that is not on
  this server is refused, and many failed tries in a row are slowed down). Choose the access,
  **Busy times only**, **Can view** or **Can edit**, and **Add**. A calendar can have up to 20 members, and a user can be in up to 50 calendars
  shared with them.
- **Busy times only** members see when you are busy, nothing else (see [Free/busy](#freebusy)
  below).
- **Can view** members see **every event** of the calendar, with its notes, place and guests; there is
  no private event yet. **Can edit** members can also add, change and delete events. In a
  meeting with guests, only its organizer (whoever made it) changes the time, the guests or the
  repetition, or deletes it; others can still change its title, place and notes.
- Changing a member's access or removing them takes effect at once, on their open devices too.
  The **Log** tab lists who added, changed, removed or left, kept for a year. A calendar you
  share shows a people icon in the list.
- Deleting a shared calendar removes it for its members first.
- Settings → **Sharing** lists your calendars with their members; **Stop sharing** there removes
  everyone from a calendar at once (each removal is in the log), and **Manage…** opens the same
  dialog. Calendars shared with you are listed there too, with **Open** (the calendar opens with
  that calendar marked in *Calendars*) and **Leave**.

Calendars shared with you are under **Shared with me** in **Calendars**, with the owner's name
below each. ⋯ there has **My colour** (yours only; the owner and other members keep theirs),
**Reminders** (as each event says, off, or a fixed time before every event, again only for you)
and **Leave…**. Writable ones are offered in the new-event form's **Calendar** choice; their
events show who changed them last. Their events are in the calendar views, *Search everything*
and reminders like your own. A read-only calendar's events open read-only.

When the owner's account is disabled, the calendar stays in your list as *Unavailable* with no
events; when the owner is deleted, it goes. An account that signs in to another mail server
(a custom server) cannot share its calendars, but it can be a member.

Agents (MCP) see only your own calendars, never ones shared with you. An export of your data
holds your own calendars' events and lists the calendars shared with you (owner and role), not
their events.

### Free/busy

Shared with **Busy times only**, a calendar shows its members when its owner is busy, never what for:

- It is listed under **Shared with me** as *Availability* with the owner's name below, and its
  events show as hatched grey blocks titled *Busy* (or *Tentative* for an event marked tentative).
  Opening one shows its times and who shared it, nothing more; it cannot be changed or deleted.
- Members get the times only: no title, place, notes, guests, links, colour, repetition or ids
  reach them, in the calendar views, single events or on their phone. Back-to-back and
  overlapping events of the same kind show as one block.
- What counts as busy: every event with times, unless it is cancelled or marked *free*
  (*transparent*, as calendar apps on phones can set). All-day events are free unless a calendar
  app marked them *busy*, as Apple Calendar and Google do for new all-day events, so birthdays
  and holidays do not block whole days.
- Free/busy calendars are not in *Search everything*, give no reminders, are never seen by
  agents (MCP), and are not offered as calendars on the member's phone.
- Raising a member to **Can view** shows them every event at once; lowering a member to **Busy
  times only** hides the details at once, on their open devices and on their phone at its next request.

## Booking pages and share links

A **booking page** lets others book time in one of your own calendars, a **meeting poll** finds a
time that suits a group, and a **share link** shows a calendar read-only to anyone who has it.
**Bookings and polls**, in the calendar's side panel under the calendars (in the menu at the top
left on a phone, and in the menu of the arrow beside **+ Event**), lists all of them, from every
calendar: each with its calendar and how it stands (a poll's answers, *Waiting for you to pick a
time*, the time picked; a page's bookings coming, those waiting for your approval, and whether it
is yours alone or a team's; a link's level), with *Copy link*, the public page, and *Open* or
*Edit*. A count on the entry (and a dot on the arrow) says how many things wait for you there: polls
whose voting ended without a time while one is still ahead, and bookings to approve. Settings →
Calendars → *Bookings and polls* leads there too.

To make one, choose **Meeting poll** or **Booking page** in the arrow's menu beside **+ Event** (or
the buttons at the top of *Bookings and polls*) and pick the calendar it goes into: your default
calendar is chosen, and only your own calendars are offered. Each calendar also has them under ⋯
in **Calendars**: **Booking pages and links…** (where share links are made) and **Meeting polls…**.
A calendar for a shared resource (*Sauna*, *Laundry room*) is a calendar of your own like any
other: make one with *New calendar* and give it a page.

### Booking pages

**New page for free times** (for a person) or **New page with fixed slots** (for a resource):

- **Free times**: your hours per weekday, the lengths offered (say 30 and 60 minutes), how often a
  time may start, time kept free before and after each booking and each busy time, the minimum
  notice and how many days ahead people may book. Your busy times block slots: always those of the
  page's calendar, and those of the calendars you tick under *Busy times from* (your other calendars,
  Google, Outlook, CalDAV and subscribed ones). One booking per time.
- **Fixed slots**: a grid of slots per weekday, made from the days, a stretch and a length (07–10,
  10–13, 13–16; or hourly from 16:00 to 22:00). Each slot takes as many bookings as *Bookings per
  slot* (one by default). Limits per person: bookings a week (Monday to Sunday), a month, and open
  bookings (not yet over). Other events in the calendar close a slot (the sauna closed for
  cleaning), as do busy times of the calendars you tick.
- **I approve each booking**: a booking waits for you; it shows in the calendar as a tentative event
  until you **Approve** or **Decline** it under *Bookings*, and the booker hears by mail.
- **Who may book**: anyone with the link, users of this Rave, both, or only the users you list (by
  login). Someone with the link gives their name and address and gets a mail with a link to
  confirm the booking; until they open it (30 minutes) the time is held for them, after that it is
  free again (opened later, the link still books the time if it is free then). This keeps anyone
  from filling your calendar with addresses that are not theirs. That mail names the page, the
  time and what they picked from your lists (the service and the other choices, in your own
  words), never the booker's own words (their name, typed answers or message), so nobody can use
  your page to mail their text to a stranger. Once the address is confirmed, the booking's mail
  repeats their typed answers and message too.
  Users signed in to this Rave book at once, without the mail. A page for users of this Rave shows
  others no times at all. An account that signs in through a mail server of its own (allowed with
  `ALLOW_CUSTOM_MAIL_SERVERS`) is not a user of this Rave here: anyone can sign in as any address
  that way, so it sees and books a page as someone with the link does.
- **People with the link**: *Confirm by mail* (as above; pages made before this choice keep it) or
  **Book at once, without the mail**, as most booking services do: the booking counts straight
  away (or, with *I approve each booking*, waits for you) and the invitation, with the link to
  cancel or move it, goes to the address given at once. The trade-off: anyone can book in someone
  else's name, and the invitation then goes to that address; like a confirmation mail, it carries
  the page, the time and the choices, not the booker's name, typed answers or message. The
  [limits](#limits-and-the-server) count these bookings as they count unconfirmed ones, so a page
  that books at once lets no more mail through than one that confirms. Guests (below) need *I
  approve each booking* on such a page: nobody else vouches for the booking before they are
  mailed.
- The page's times are on its time zone (yours unless you choose another); visitors see them in
  their own zone.

Visitors see the page's length under its title (on a page with a service, once they pick one), then a week at a time: the days with free times are
marked, and picking one shows that day's times. Picking a time opens the booking form beside the
times (below them on a phone). The page is in the visitor's browser language.

*Copy link* gives the page's address (`/b/<slug>`, a random one nobody can guess); *Bookable* off
makes it answer as if it did not exist, and deleting it ends the link for good (events already
booked stay in your calendar).

**Bookings** are events in the page's calendar, titled with the page and the booker's name, with
their address, the answers to the page's questions and their message in the notes and the booker
(and the guests they added) as guests, so Rave mails them the booking as
an invitation (from the calendar's *Send invitations as* address, through your outbox, like any
invitation: see [Invitations](#invitations)); their calendar adds it. *Bookings* at the page lists
them; *Cancel* there (or deleting the event in the calendar) sends the booker a cancellation.
Someone who booked with the link gets a link in their mail to cancel or move the booking; users of
this Rave find theirs under Settings → Calendars → **My bookings**, with *Cancel* and *Move* (which
opens the page to choose another time). A move is checked against the page again and mailed as an
updated invitation. On a page where you approve each booking, a booking its booker moves waits for
you again: tentative and without the booker as a guest until you approve it (their calendar lets
the old time go, with a mail that the request was received).

Two people taking the last place of a slot at the same moment: one gets it, the other is told the
time is no longer free. Mails go out from your account: while Rave keeps no mail login of yours (you
have not used Rave for a while), they wait for your next sign-in, and a booking waiting for its
confirmation mail is held for two hours instead of 30 minutes.

#### Questions, guests and consent

The booking form always asks for a name, an address (both filled in for users of this Rave) and
an optional message. Under **Questions**, **Guests and consent** a page can ask more:

- **Questions**: up to 10, each a *short text* (one line, up to 200 characters), a *long text* (up
  to 2,000) or a *choice* of one of up to 20 options, *Required* or not, asked in the order you
  give them (*Move up*, *Move down*). The booking form shows them after the name and address, and
  a booking is refused without its required answers. The answers, labelled by their question, are
  in the booking's notes in your calendar (and in each host's copy on a [team page](#team-pages)),
  under *Bookings* at the page, and in the booker's own view of the booking. They are shown as
  plain text everywhere, never on a [share link](#share-links) (not even with *All details*), and
  not in what the booker's guests get (below).
- **The service**: on a page for free times, one choice can be the page's service (*This is the
  service*): each option has its own length (5 minutes to 12 hours), which takes the place of the
  page's *Lengths*. A cut takes 30 minutes, a colouring 90. Visitors pick the service first; the
  days and times shown are then those free for its length, and the booking takes the length of
  the option picked, whatever the browser sends. A moved booking keeps its service and length;
  to book another service, cancel and book again. On a team page the length counts for every
  host's free times as the page's own lengths do. A page with fixed slots has no service: the
  slot sets the length.
- **Guests a booker may add** (0 to 5, none by default): addresses the booker adds, invited to
  the booked event with them, so they can answer and their calendar adds it. Guests are invited
  only once the booking counts: never while the booker's own address waits for its confirmation
  link, nor while a booking waits for your approval (they are invited when you approve it). On a
  page that books at once, guests are allowed only with *I approve each booking*. A
  move or a cancellation reaches them too. What guests get names only the page and the time: not
  the booker's name, answers or message, nor the booker's link to cancel or move it, and the
  invitation's notes say only that it was booked on the page. So a page cannot be used to mail
  someone else's words to strangers, and each guest counts against the limits
  [below](#limits-and-the-server).
- **Ask to accept a policy**: a link text (*I accept the privacy policy*) and its `https` address.
  The booker must tick the box to book; when they did, with the text and address then, is kept
  with the booking and written in its notes.

A booking cancelled or declined keeps no answers or guests; an unconfirmed booking's go a week
after its hold ran out, and its confirmation link stops working then. Deleting the page deletes
its bookings with them.

### Team pages

A page for free times can have **Hosts**: *Only me* (as above), or a team of you and other users of
this Rave:

- **A team, all together**: the page offers only the times when you and every host are free, and a
  booking goes into every host's calendar (an interview panel, a meeting with a whole team).
- **A team, in turn** (round robin): the page offers a time when at least one of you is free, and
  each booking goes to one host who is free then: the one with the fewest bookings on the page
  that hold a place (from 30 days back on), then the one whose last booking is the oldest. A
  booking that is moved keeps its host while they are free at the new time.

Save the page, then invite hosts by their login under *Hosts*. An invited user is **not a host until
they accept**: they find the invitation in Settings → Calendars → **Team booking pages**, choose the
calendar of theirs bookings go into and whether their other calendars (Google, Outlook, CalDAV,
subscriptions) count as busy too, and press *Accept*. Until then nothing of their calendars is read.
A host can change that calendar, or *Stop hosting*, at any time there; you can remove a host at the
page.

What each side sees:

- The page and its visitors see only when hosts are free, never a host's events; you see only who
  accepted, not which calendar they chose.
- The booking's event, with the booker as a guest and the invitation mailed from your account, is
  in the page's calendar, and names the hosts it went to; *Bookings* at the page lists them too.
  Each other host gets a copy in the calendar they chose, with the same notes (the answers to the
  page's questions and the message), which moves with the booking and goes
  when it is cancelled or declined.
- When a host leaves or is removed, their times no longer count and no new bookings go to them.
  Bookings they already have stay, in both calendars (they may delete theirs); a move of one of
  them picks hosts among those still on the page.

Give a team page a calendar of its own: on a round-robin page its calendar holds the bookings of
every host, which would otherwise show as your own busy time elsewhere (your free/busy, your other
pages). Two different pages can book the
same host at the very same moment; on one page that never happens. Up to 20 hosts per page, and a
user can be on 50 team pages.

### Share links

**Make link** gives a read-only link to the calendar with what it shows:

- **Busy times only**: when the calendar is busy, nothing else (as [Free/busy](#freebusy) shares do);
- **Times and titles**;
- **All details**: also the place, notes and meeting link. Guests are never shown.

A booking shows by its page's name (*Sauna*) at the first two levels, and with the booker's name
and message under *All details*; the booker's address, the answers to the page's questions and
the logins of a team's hosts and of the page's owner are never shown (a team host's copy, or a
booking of a page since deleted, shows only who booked). A link shows 30 days back
and a year ahead at most, as its feed does.

The link opens a page (`/c/<token>`) that lists the events two weeks at a time in the viewer's zone,
and has the address of the same calendar as a feed for calendar apps (Google, Outlook, Apple
Calendar: "subscribe" or "add calendar from URL"), covering 30 days back and a year ahead. *Revoke*
ends a link at once, in the browser and in calendar apps.

### Meeting polls

Agreeing on a time by mail takes many messages. A **meeting poll** proposes a few times, and each
person answers **Yes**, **If need be** or **No** to each; the time you pick becomes an event with
everyone invited. Choose **Meeting poll** in the menu of the arrow beside **+ Event** (or **New
poll** under **Meeting polls…** at one of your own calendars in **Calendars**):

- **Times to choose from**: starts in your zone, all of one length (30 minutes, an hour, ...). The
  people answering see them in their own zone.
- **Who takes part**: *anyone with the link* (no account needed: they give a name, and may give an
  address to get the invitation), or *only people I invite*: add them by name and address under
  *People* once the poll is saved, and each gets a mail with a **personal link**. Anyone who has
  that link can answer in their name, as the mail says. *Send again* mails a new link (the old one
  stops working).
- **People see each other's names and answers**: on by default; off, everyone sees only the counts
  per time and their own answers. Nobody but you ever sees anyone's address.
- **Answer by**: a deadline. A day before it, people you invited who have not answered get a
  reminder (with a new personal link); at the deadline voting ends and, unless the time is picked
  by itself, you get a mail to pick one.
- **Pick the time by itself**: once every *required* person has answered, the earliest time they
  all said Yes to (If need be is not enough) becomes the event, and you get a mail. At the deadline
  the same rule runs with those who answered (everyone who answered, when nobody is required).
  People you invite are required unless you untick *Required* at them.

*Copy link* gives the poll's address (`/p/<slug>`, a random one nobody can guess); *Share…* puts
it in a new mail, a chat room's message box (with [chat](chat.md) on) or a note.

**Answering.** The page lists the times with the answers counted and, when the poll shows them,
everyone's names and answers with a total per time. Once at least two people have answered, the
time most can make (the most Yes, then the most Yes or If need be) is marked *Best so far*; none
is marked while every time is level. Each click saves: the page says *Saving…* and *Saved*, and
clicks in quick succession go as one save, a few seconds apart at most, so the limits below are
not reached by answering normally (if they are, the page saves again by itself shortly). Someone
with the link answers without an account: they give their name first (and may give an address),
then answer; the browser they answer in remembers them, so they can change their answers later
from there (in another browser they would answer as someone new). The page is in the visitor's
browser language. An address typed there counts only after its owner opens the
link Rave mails to it, so nobody gets invitations sent to addresses that are not theirs; that mail
carries only the poll's title. Users signed in to this Rave answer as themselves: the page shows
which times clash with their own calendars (their own events only, never anyone else's), and they
can tick **Hold my Yes times as tentative** (saved when ticked, like the answers), which puts
those times in their default calendar as tentative events until the time is picked (or the poll,
or its organiser's account, is deleted). Everyone who takes part can comment; you can remove
any comment.

**Picking the time.** Under the poll, **Pick** at a time makes it an event in the poll's calendar
with everyone who has an address as a guest (the people you invited, the addresses confirmed and
users of this Rave), and Rave mails them the invitation as it does for any event (see
[Invitations](#invitations)). The tentative holds go. **Reopen** cancels that event (the guests get
the cancellation) and opens voting again with every answer kept; **End voting** stops answers
without picking. Deleting a poll ends its link; an event already made from it stays in your
calendar.

### Limits and the server

- Not in the public demo. An administrator turns off booking and answering polls without an
  account, and share links, with `CALENDAR_PUBLIC_PAGES=false` (booking pages and polls then work
  only for users of this Rave, and only they can be invited to a poll); taking part without an
  account also needs `WEBAUTHN_RP_ORIGIN`, the address the mailed links point to (see
  [Configuration](configuration.md)). A reverse proxy must let the public pages through
  ([Reverse proxy](reverse-proxy.md#booking-pages-and-share-links)).
- Per page: 60 bookings an hour (bookings never confirmed do not count), and at once 20 unconfirmed
  ones, 2 per mailbox (`a.lice+x@` is `alice@`) and 5 per mail domain. Per client address: 3
  unconfirmed bookings per page and 10 confirmation mails an hour on the whole server. On a page
  that books at once, a booking with the link counts as unconfirmed for as long as it would have
  been held (30 minutes, or two hours), even once cancelled, and its invitation takes the
  confirmation mail's place. Requests
  are limited per client address and page (60 views and 10 bookings or mailed-link requests a
  minute) and per page (600 views and 20 new bookings a minute); the confirm, cancel and move links
  have no page-wide limit, so a flood of bookings never locks a booker out of their own. Up to 50
  pages per user and 10 share links per calendar.
- Guests (see [Questions, guests and consent](#questions-guests-and-consent)): each guest takes
  one of the 10 mails an hour of the booker's client address (or signed-in account), with the
  confirmation mail, so someone with the link can add at most 9 in an hour on the whole server;
  a page invites at most 60 guests an hour (those of bookings still waiting for their
  confirmation count); and their invitations count against your own invitations an hour and a
  day, as any invitation you send does ([Invitations](#invitations)).
- Meeting polls: up to 100 times and 100 people per poll (no more than an event can invite), 300
  comments of at most 1,000 characters, and 50 polls per user. People joining with the link: 5 per
  client address and 60 in all per poll an hour; 20 confirmation mails a day still waiting for
  their confirmation per poll (2 per mailbox, however often someone changes their address),
  within the same 10 confirmation mails an hour per client address as booking pages. Answers and comments count against the per-address request limits above, and a
  poll takes 20 of them a minute from everyone together. A poll
  is deleted 90 days after its last time.
- The mails to bookers and to the people in a poll are in the language the page was in when they
  booked or last answered (the page follows their browser, or their own setting when they use this
  Rave), with dates written the way that language writes them and the time in the booker's own time
  zone. Where nobody chose one (a booking's guests, bookings made before Rave kept the language,
  people you invite who have not opened the poll yet) the mails are in your own language (Settings →
  Appearance → Language), as are the mails to you and your hosts. Their calendar shows the event
  in their own language either way. A booker's mails come as plain text and as a simple formatted
  page (the page's title, the time, what they picked and the links as buttons, with no images or
  anything loaded from elsewhere); the guests' stay plain text.
- An account that signs in to another mail server cannot have booking pages, polls or share links;
  it takes part in a poll as someone with the link does.

## Invitations

When an event in one of Rave's own calendars has guests, Rave emails them the invitation, then its
changes, and a cancellation when you delete it. The mail carries the event in the standard
calendar format (iMIP), so Gmail, Outlook, Apple Calendar, Thunderbird and Rave itself show it with
*Accept* and *Decline*. The same goes for a CalDAV calendar whose server does not send invitations
itself (Radicale, Baïkal). Servers that do (Nextcloud, iCloud, Fastmail), Google and Outlook mail
their guests themselves, and Rave leaves it to them, so nobody gets two invitations.

- **Before you save**, the event form says *Rave will email invitations to 3 guests from
  alice@example.com*. Untick *Email the guests* to save without telling them this time (fixing a
  typo in the notes, say).
- **Before you delete**, the confirmation says *Rave will email a cancellation to 3 guests from
  alice@example.com*, with the same *Email the guests* box. Untick it to delete the meeting (one
  occurrence, the following ones or the whole series) without telling the guests: a meeting that
  was never sent, or one you already called off in person. The box is ticked again each time.
  Where Google, Outlook or the calendar server mail the guests, the confirmation says nothing and
  they decide.
- **From which address**: the calendar's organizer address, chosen under ⋯ at the calendar in
  *Calendars* → *Rename or recolour…* → *Send invitations as*, else your default address. The
  address of a shared mailbox never sends invitations. The mail goes through the outbox like any
  other (and through that address's own mail server, if it has one); it is not copied to Sent.
- **What the guests get**: a new time, place or repetition asks them again (their answers go back
  to *No answer yet* once the update is emailed; a change you keep to yourself leaves them as
  they are); a new title or notes only informs them. A guest you remove gets a cancellation (the
  form says so, also when you remove every guest), and deleting one occurrence of a repeating
  meeting cancels only that one and keeps the answers. Someone never emailed about a meeting is
  never emailed its cancellation.
- **Answers**: when a guest answers, *Accepted*, *Declined* or *Maybe* shows next to their address
  in the event. Rave applies answers as the mail arrives (when Settings → Search → *Search
  indexing* is *Full text*, as it is for new users), else when you open the mail. Only an answer
  whose From is the guest's own address (one address, not a name that looks like one; a
  `Sender:` header does not count) counts, and one that fails the sender check (DMARC at a server
  you trust, see [Sender check](privacy-security.md#sender-check)) is ignored. Without a trusted
  server (`TRUSTED_AUTHSERV_IDS`, or one you trusted yourself) a forged From is not caught, so
  the From address alone decides.
- **Meetings you are invited to**: once an invitation is in your calendar (you answered it with
  the card's buttons), an update from its organizer moves the event and a cancellation marks it
  cancelled, in the same way. Only mail from the organizer's address does that, and an
  invitation never adds an event to your calendar by itself.
- **Limits**: at most 100 guests per event, and per user 200 guests mailed an hour and 1,000 a
  day (each guest of each message counts; an administrator can change these with
  `ITIP_MAX_PER_HOUR` and `ITIP_MAX_PER_DAY`). Past a limit the event is saved and Rave says the
  guests were not emailed; save it again later to send the change.
- What was sent and what came back shows under Settings → Server → Activity (*Invitations*,
  *Calendar replies*).
- **Shared calendars**: a meeting belongs to whoever made it (changing it never makes it yours).
  When you make one in a calendar someone shares with you, Rave mails its guests from your own
  address (your outbox, your limits), and the answers that come to you show on the event in the
  shared calendar. Nobody else mails for it: not the calendar's owner and not another member, even
  when they change its title or notes; the same goes the other way for the owner's meetings. Once
  its maker may no longer change the calendar (removed, or made a reader), the meeting is the
  owner's. The owner may always delete an event of their calendar.
- Agents (MCP) tell guests the same way, but only with the scope `mail.send`.
- Not in the public demo: events keep their guests, nobody is mailed.

## Bookings found in mail

Confirmation mail for a flight, a train or bus trip, a hotel stay, a restaurant table, an event
ticket or a rental car often carries the booking in a machine-readable form as well
([schema.org](https://schema.org/Reservation), as JSON-LD or microdata; airlines, rail
companies, hotel chains and booking sites put it there for Gmail and Outlook). Rave reads it on
your server when the mail is opened or indexed, and shows a card above the message:

- **What and when**, on the clock where it happens: *Flight EX 1415 ARN → CPH, Tue 12 Jan
  2027, 07:05–08:15*, with the full route or the address, terminal or platform, seat, the size
  of the party, who it is for and the booking reference. A round trip, or several flights in one
  booking, is a line each; the same flight for several people is one line with all their names.
- **Add to calendar** makes an event in your default calendar (or the one you pick when you have
  several) with the title, place and details. When the mail gives the times with their UTC
  offset (most airlines do), the event is at that exact time in any time zone, also when a flight
  lands in another zone than it left; times without an offset are taken as your browser's zone.
  An arrival the mail gives without its offset after a departure with one keeps the clock time
  the mail gives (Rave does not guess the other airport's zone). A hotel stay by dates is an
  all-day event from the day you check in through the day you check out, stored as the event
  form stores days.
- **Adding again updates** the event instead of making a second one, also from a later mail about
  the same booking (a new departure time, a changed booking): the card then says *In your
  calendar* and offers *Update in calendar*. A booking is the same one when it has the same
  booking reference and flight, train or place. If you delete the event, *Add to calendar* makes
  a new one. When a newer version of Rave reads the mail again and the booking's key changes
  with it, the event stays linked (the same place in the same mail, the same kind and start).
- **Cancelled bookings** are shown struck through, with *Remove from calendar* when you had added
  them. Rave never adds, moves or removes an event by itself.
- **Happening soon**: the calendar's side panel (its toolbar while the panel is hidden, the side
  drawer on a phone) lists the
  bookings of the next 14 days, and those under way, soonest first: click one to open its mail,
  *+* to add it to the calendar, *×* to dismiss it (with *Undo*). When a booking was mailed more
  than once, the newest mail's version is shown.

Only mail outside Junk/Spam and Trash is read, and a booking whose mails all went to the trash
leaves the list. Nothing is guessed from the text of a mail. Nothing is sent anywhere and no AI is
involved. The kinds read are `FlightReservation`, `TrainReservation`, `BusReservation`,
`LodgingReservation`, `FoodEstablishmentReservation`, `EventReservation` and
`RentalCarReservation`; mail opened before this version is read the next time you open it, and
new mail as it is indexed (Settings → Search → *Full text*) or opened.

### Boarding passes, Wallet passes and senders without schema.org

Many senders put no schema.org data in their mail. Rave also reads, in mail up to 60 days old:

- **Boarding passes**: the barcode (PDF417, Aztec or QR) on a boarding pass sent as a PDF or a
  picture holds the passenger, the booking reference, the flight, the airports, the seat and the
  day of the flight (IATA's BCBP format). The barcode has no year and no time: the year comes
  from the boarding pass's date of issue when it has one, else from the mail's date, and the
  booking is for the whole day until a confirmation with the times (or the pass's Wallet file)
  says when. With a confirmation for the same flight (same booking reference and flight number)
  the two are one booking: the confirmation's times with the boarding pass's seat.
- **Apple Wallet passes** (`.pkpass` attachments): boarding passes, train and bus tickets and
  event tickets, with the times, places, seats and confirmation number the pass gives.
- **Rail tickets** in the UIC 918.3 barcode (the Aztec code on many European rail tickets): the
  ticket's data in the UIC's Flexible Content Barcode (FCB, versions 1.3, 2 and 3) gives a booking
  per reservation, with the train (and its brand, *ICE 123*), the stations, the departure and
  arrival on the local clock with their UTC offsets, the coach, seat and class, the travellers and
  the booking reference; a ticket without a reservation that is valid on one day (or that day and
  the next) from one station to another is a booking for that day. Passes, season tickets and
  the other kinds give none. A station the ticket gives by its code only is shown by that code.
  Signed formats that need the issuer's keys, and the newer UIC 918.9 (DOSIPAS) barcodes, are
  left alone.
- **Rules per sender**: small rule files that read a sender's confirmations (the booking
  reference, times and places by fixed patterns) for senders that send no schema.org data. A
  rule only reads mail from its own sender, and only when the sender check found that it really
  is (see below), and gives nothing at all when the mail no longer looks as it expects. Rave ships rules for these senders, one booking per journey, flight or stay;
  administrators can add their own ([Rules per sender](#rules-per-sender)):
  - **SJ** (Swedish railways): the booking confirmation, in Swedish.
  - **Eurowings**: the passenger receipt, in English.
  - **SWISS**: the booking confirmation, in German.
  - **Brussels Airlines**: the booking confirmation, in English.
  - **Iberia**: the e-ticket and itinerary, in German and English (the traveller as "SURNAME,
    GIVEN NAME").
  - **Amadeus**: the travel document agencies send from Amadeus, its flights only (the traveller
    as "SURNAME/GIVEN NAME").
  - **FCM Travel / Travellink**: the booking confirmation, in English and Swedish, its flights.
  - **RegioJet / Student Agency**: the electronic ticket for buses and trains, in Czech and
    English, one booking per way.
  - **a&o Hostels and Hotels**: the booking confirmation, in English (the stay's days; no guest
    names, which the mail gives in two separate fields).
  - **Norwegian**: the travel documents and the boarding pass mail, in Swedish (the cities have
    no airport codes; the passengers as "SURNAME/GIVEN").
  - **Booking.com**: the booking confirmation, in English and Swedish (the stay's days, the
    property and its address, the guests; not the taxi bookings, which are no kind of booking
    Rave knows).
  - **WitBooking** (the booking engine many hotels and campsites send their confirmations
    from): the booking confirmation, in English and Spanish (the stay's days, the property and
    its address; no guest names).

Pictures and PDFs are read for barcodes by the same worker process, with the same limits, as the
text recognition of attachments; at most three per message and up to 10 MB each. The text of PDFs
is read only for a sender with a rule that reads it (`source = "pdf"`), and only when the sender
check found that it really is that sender. This happens in the
background, after the message is opened or when Rave fetches it for search: when its attachments
hold a booking, the open message shows the booking card as soon as they are read, and "Happening
soon" lists it.

#### Rules per sender

A rule is a small TOML file for one sender. It names the sender's domains (`from`; a domain
under one of them counts too), what the subject and the text must contain (`subject`: one of
these; `markers`: all of these, any case), and a regular expression per field whose first group
is the value. It reads the mail's HTML made plain (tags removed, one line per paragraph or table
row, spaces made single, lines trimmed and runs of blank lines made one, at most 64 kB), else its
plain text; `source = "ticket"` reads the printed layout of the rail tickets in the attachments'
barcodes instead, and `source = "pdf"` the text of the mail's PDF attachments (each on its own, at
most three a mail, up to 64 kB of text each, read in mail up to 60 days old by the same reader and
worker process, with the same limits, as search reads attachments with; a PDF without a text
layer, a scan, gives nothing). Patterns are per line (`^` and
`$` are a line's start and end), case-sensitive unless they say `(?i)`, and run in linear time.
Dates and times come from named groups: `day`, `month` (a number or a month's name, also in
Swedish), `year` (optional: then the mail's), `hour`, `minute`, `ampm`, or `iso`. An end with
a time alone is on the start's day, or the next day when it is earlier. `each` makes one booking
per part of the text starting where it matches (each journey of a round trip, at most 40 parts;
a pattern that can match empty text is refused); a reference or travellers given once count for
every part.

**Only mail that really comes from the sender.** A From address is easy to forge, and a rule
trusts it: it reads the mail as the sender's and fills in fixed values such as the carrier's
name. So a rule reads a mail only when a receiving server Rave trusts (`TRUSTED_AUTHSERV_IDS`, a
connected account's provider, or one the user trusted from a message: the [sender
check](privacy-security.md#sender-check)) found DMARC passed for the From domain, or a DKIM
signature valid for it (the same organization's domain counts). Without such a server the rules
read nothing; schema.org data, Wallet passes and boarding passes are read as before. Of a From
with several addresses only the first counts.

```toml
id = "example-rail"            # unique; the same id as a built-in rule replaces it
kind = "train"                 # flight, train, bus, lodging, restaurant, event, rental_car
from = ["rail.example.com"]
subject = ["Booking confirmation", "Bokningsbekräftelse"]
markers = ["Your journey", "Booking reference"]
name = "Example Rail"          # a fixed value for name, number, gate or seat
cancelled = ["has been cancelled"]  # in the subject or text: the booking is cancelled
each = '^(Outbound|Return)$'

[fields]
reference = '^Booking reference:\s*([A-Z0-9]{6})$'
start = '^Departs:\s*(?P<day>\d{1,2}) (?P<month>\p{L}+) (?P<year>\d{4}) (?P<hour>\d{1,2}):(?P<minute>\d{2})$'
end = '^Arrives:\s*(?P<hour>\d{1,2}):(?P<minute>\d{2})$'
from = '^From:\s*(.+)$'
to = '^To:\s*(.+)$'
number = '^Train\s+(\d{1,5})$'
seat = '^Seat:\s*(.+)$'
people = '^Passenger:\s*(.+)$'  # every match
```

The fields are `reference`, `number`, `name`, `from`, `to`, `from_code`, `to_code`, `place`,
`address`, `start`, `end`, `seat`, `gate`, `party_size`, `people` and `url`. A booking needs
`start`; a trip also `from` and `to` (or their codes), anything else a `name` or `place`.
When a field a booking needs is not found the rule gives nothing, so a sender that changes its
mail gives no booking rather than a wrong one. Write patterns for the text as it is made plain,
not the HTML: the full description is in `backend/crates/itinerary/src/rules.rs`, and
`rules/examples/` has rules for made-up senders with their mails in `fixtures/`.

**Your own rules.** Put rule files in a directory and point `BOOKING_RULES_DIR` at it
([configuration](configuration.md)); Rave reads them at start, logs each one (read, replacing a
built-in rule, or skipped with the reason: for a file that is not valid TOML, where, by line and
column, not the text) and never stops for a bad one. A symbolic link is followed when it points
to a regular file (as mounted configuration in containers has them); one to anything else is
skipped.

**Contribute a rule.** Rules for more senders are welcome as pull requests: the rule in
`backend/crates/itinerary/rules/`, added to `BUILTIN` in `rules.rs`, a sample mail in `fixtures/`
that follows the sender's layout line by line with **made-up data only** (Alice Example, an
invented booking reference and times; never a real mail), and a test that the rule finds the
bookings in it and nothing in the sender's other mail (reminders, newsletters). A sample may also
come from [KDE Itinerary](https://invent.kde.org/pim/kitinerary)'s test data
(`autotests/extractordata/`, CC0), with every personal detail replaced and a `.license` file
naming its source beside it (`fixtures/README.md`); KDE Itinerary's extractor scripts are LGPL,
so never base a rule on them.

## Calendars on your phone (CalDAV)

Rave is a CalDAV server too: your own calendars, and the calendars other users share with you,
sync both ways with DAVx⁵ on Android, Calendar on iPhone, iPad and Mac, Thunderbird and other
CalDAV apps. Events you add, change or delete on the phone are in Rave at once, and the other way
round at the phone's next sync.

**Set it up** under Settings → Apps & access:

1. *Give access* → *Calendars and contacts on my phone*, name it after the device (*My phone*), choose under
   *Expires* whether it stops working on a given day, and copy the password: it is shown only
   once. Tick *Also for Files (WebDAV)* if the same app should also reach
   [Files](files.md#mount-on-your-computer-webdav) (DAVx⁵ with a file app, say). Creating one asks
   for your password again.
2. In the app, sign in with the server address shown there (`https://mail.example.com/dav/`), your
   Rave login as the user name, and the app password. Your account password never works there, so
   two-step verification still holds.
   - **DAVx⁵** (Android): *Add account* → *Login with URL and user name*, then tick the calendars to
     sync.
   - **iPhone, iPad, Mac**: Settings → Calendar → Accounts → Add Account → Other → *Add CalDAV
     Account*; Server is the address (just `mail.example.com` usually works too).
   - **Thunderbird**: *New Calendar* → *On the Network*, the user name and the address; it lists
     your calendars to pick from.

**What syncs**

- Your calendars, each with its name and colour. Renaming or recolouring one in the app changes it
  in Rave; a calendar made in the app (iOS, Thunderbird) becomes a new Rave calendar, and deleting
  one in the app deletes it with its events (not the calendar new events go into).
- Calendars shared with you, named *Family (Alice)*. With *Can view* they are read-only in the app
  too; with *Can edit* you can add and change events, and the same rule as in Rave holds: only
  a meeting's organizer changes its time or guests or deletes it. Your colour for a shared calendar
  is your own. Removing you from a calendar takes it off the phone at its next sync.
- Everything the app keeps in an event (attachments' links, several reminders, categories, a
  repetition Rave's form cannot edit) is kept as the app wrote it, also when you change the event
  in Rave. Extra dates an app adds to a repeating event, or an event that repeats only on chosen
  dates (as Apple Calendar and Outlook write them), show on each of those dates in Rave, with their
  reminders and as busy time. Changing the repetition in Rave's form keeps those dates (*Does not
  repeat* removes them), and *This and following events* takes the later ones into the new series.
  Dates that a change of the repetition in Rave 0.29 or earlier hid stay hidden.
- **Task lists**: your [task lists](tasks.md#task-lists-on-your-phone-caldav) of Rave's own and
  your shared boards are offered next to the calendars as to-do lists (VTODO), for apps with
  to-dos: Thunderbird, Apple Reminders, DAVx⁵ with Tasks.org or jtx Board, and Home Assistant's
  CalDAV integration (a to-do list there, so its *add milk to Shopping* works with a Rave list
  named Shopping; see [Tasks](tasks.md#task-lists-on-your-phone-caldav) for Home Assistant's own
  Shopping list). Tasks added, changed, completed or deleted there are in Rave at once.
- Contacts sync with the same kind of app password
  (switch on *Contacts* too): see [Contacts on your phone](contacts.md#contacts-on-your-phone-carddav).
- **Free/busy**: apps can ask when one of your calendars, or one shared with you, is busy (the
  CalDAV *free-busy-query*). When you add guests on an iPhone or Mac, Calendar shows their
  *Availability* for those who are users of this Rave and share at least one calendar with you
  (any role, *Busy times only* too), and your own; anyone else shows as unknown, so the phone
  never learns who has an account here. A calendar shared with you with *Busy times only* is not
  synced as a calendar to the phone.
- **Invitations**: meetings you make, change or delete on the phone are mailed to their guests by
  Rave, as if you had done it in Rave (see [Invitations](#invitations)), so the phone does not send
  its own. They go out with the mail login Rave keeps for background work, as for
  [agents](mcp.md#the-mail-login), which it has while you used Rave lately. Without it they
  **wait for your next sign-in**: when you sign in to Rave (or open it again while signed in) they
  go into the outbox, and opening the calendar says *Invitations from your phone waited for you to
  sign in and are now in the outbox*. While they wait:
  - a meeting changed several times is sent once, as it is at the end; one made and deleted
    before anything went sends nothing at all;
  - the limits count them when they go, not before; past a limit the rest waits for the next
    time and the calendar says how many guests are still waiting;
  - after 14 days without a sign-in they are dropped and never sent (Settings → Server → Activity
    says so, and the calendar tells you once);
  - a meeting in a calendar shared with you goes only while you may still change that calendar.

  Apps that show it say per guest what became of the invitation (the server's *SCHEDULE-STATUS*):
  *pending* (1.0) while it waits, *sent* (1.1) once it is in the outbox, *not delivered* (5.1)
  when it was refused or dropped after 14 days, and *no permission* (3.8) when the shared
  calendar no longer lets you change it.
- An app password stops working when you change your password, when you revoke it, and after 90
  days without use (`FILES_WEBDAV_IDLE_DAYS`). Each app password may make 300 requests per 5
  minutes and 4 at once, more than a phone's sync needs.
- **Size limits**: one event (with its changed occurrences) up to 512 kB as the app sends it; up to
  20,000 events and 50 MB of events from apps per calendar (a full calendar refuses new events but
  still takes changes that do not make an event bigger); at most 16 MB of events in one answer. Apps fetch events a few at a time, so they never meet the
  last one; an app that asks for a whole calendar with its events in one sync gets it in parts.

**Home Assistant**: its CalDAV integration signs in the same way (the address, your login and an
app password) and turns your calendars into calendar entities and your task lists into to-do
lists. To let its voice assistant use Rave
too, see [Home Assistant](mcp.md#home-assistant) in AI agents; Settings → Apps & access has a
Home Assistant section with both addresses.

An administrator turns this off with `CALDAV_SERVER_ENABLED=false`. It is never on in the public
demo. Behind a reverse proxy, `/.well-known/caldav` and the DAV methods must reach Rave: see
[Reverse proxy](reverse-proxy.md#caldav-and-carddav-calendars-and-contacts-on-your-phone).

## Moving and resizing events

**With the mouse.** In the day and week views, drag an event to another time or day; drag its top
or bottom edge to change when it starts or ends. It snaps to 15 minutes; hold **Alt** (**Option**
on a Mac) for 5. While you drag, an outline shows where it goes with its new times, and
**Escape** puts it back. Dragging near the top or bottom of the hours scrolls them. In the month
view, and in the week view's all-day row, drag an event to another day: it keeps its time of
day, and an event over several days moves whole (its days are outlined), whichever of them you
take it by.

**With a finger.** Press and hold the event for a moment, then drag. A finger that moves at once
scrolls the hours or swipes to the next week or month as before; holding and letting go without
dragging opens the event's menu, as a long press always did.

**With the keyboard.** Open the event's menu (right-click, the menu key or Shift+F10 on it) and
choose **Move…**. The arrow keys move it (up and down by 15 minutes, 5 with Alt; left and right
by a day; in the month view up and down by a week), Shift with up and down changes when it ends,
**Enter** saves and **Escape** cancels. Screen readers hear the new time at each step.

After a move, a message says where it went, with **Undo** to put it back (the undo shortcut works too).

- A **repeating event** asks the same as changing its time in the form: *This event*, *This and
  following events* or *All events* (see [Repeating events](#repeating-events)). Undo after *This
  and following* moves the new series back; the series stays split.
- **Not movable**: events of read-only calendars (subscriptions, read-only Google, CalDAV and
  Outlook calendars, free/busy blocks), meetings someone else organizes, meetings in a shared
  calendar whose times are their organizer's, and cancelled events. They open as before when
  clicked.
- **Meetings with guests**: the guests get the change as from the event form, but not at once.
  So that fine-tuning a time by dragging it about does not send a mail for every step, the update
  waits a minute after the last move (each further move starts the minute again) and then goes
  once, with the final time. The message says so and has **Send now**. If the meeting is back at
  the time the guests have before the minute is up (with Undo, or dragged back), nothing is sent
  and their answers stand. The waiting update is in the server's outbox, so it goes even when you
  close Rave. A change saved in the event form meanwhile replaces it at once; deleting the
  meeting, or changing it with *Email the guests* unticked, takes it back, so the guests never get
  an update for a meeting that is gone. Until the update goes, an answer a guest sends to what
  they have counts (also after an Undo), and they are asked again once it is sent. This holding back is
  for Rave's own calendars, where Rave mails the guests; Google, Outlook and CalDAV servers that
  send their own invitations get the change at once and tell the guests themselves, and CalDAV
  calendars Rave schedules for send it at once. Changes made in the event form are sent at once,
  as before.

## Repeating events

**Creating one.** In the event form, click **+ Repeat** (*+ Upprepa*) and pick one of the quick
choices, which follow the start date: *Daily*, *Every weekday (Monday to Friday)*, *Weekly on
Wednesday*, *Monthly on day 16*, *Monthly on the third Wednesday*, *Annually on December 16*. Or
choose **Custom…**: every N days, weeks, months or years; for weekly, which days; for monthly, on
the day or on the nth weekday; and when it ends: never, on a date, or after a number of times (at
most 1,000). The line below says the rule in words ("Every 2 weeks on Monday and Wednesday, until
Mar 31, 2027"). This works for Rave's own calendar and for a Google calendar chosen in the form; a
Google series gets your time zone, so its times stay put when daylight saving time changes.

**Changing one.** Open an occurrence, click **Edit**, make the change and save. Rave asks what it
applies to:

- **This event**: only this occurrence. It keeps its place in the series, and the others are as
  before. (Not offered when you changed the repetition itself.)
- **This and following events**: this occurrence and the ones after it. The series is split in
  two: the old one ends before this occurrence, a new one starts here with your changes. An end
  "after N times" is shared out, so the two together still have N.
- **All events**: the whole series. Moving the time of one occurrence moves all of them by as
  much, on the clock (09:00 stays 09:00 across daylight saving time). Occurrences you changed one
  by one keep their own changes; the fields you did not change in them follow the series.

**Deleting** asks the same: *This event* removes one occurrence, *This and following events* ends
the series before it, *All events* removes the whole series with any occurrences changed on their
own. Reminders follow all of this: a moved occurrence reminds at its new time, a removed one not
at all.

Good to know:

- In a **Google calendar** the same three choices use Google's own model, so other Google
  calendar apps show the result the same way. *All events* sends Google only what you changed, so a
  Meet link, guests' answers and anything Rave does not show are kept. Guests get Google's update
  when the event has any.
- A Google meeting that **someone else organizes** cannot be changed unless the organizer lets
  guests change it: Rave shows *Someone else organizes this event* and no Edit. You can still
  answer the invitation or remove it from your calendar.
- Events of **subscribed calendars** stay read-only, and so do CalDAV calendars the server does
  not let you change (shared to you read-only, for example).

## Subscribing to a calendar

1. Settings → My account → **Accounts** → *Calendar subscriptions* → **Add subscription**, or
   click a `webcal://` link in a mail (the installed app also opens `webcal:` links from other
   apps).
2. Paste the address (`https://…` or `webcal://…`), and choose a name (empty: the calendar's own),
   a colour, how often to refresh and, if you want, a reminder before each timed event. The
   calendar's own alarms are not used.
3. The events appear in the month, week and day views within a few seconds. They are read-only:
   the event shows *From subscription …* and has no Edit or Delete. Change them at the source.

The list shows when each subscription was last updated, how many events it has, and in words what
went wrong if a refresh failed (the address is gone, it gives a sign-in page instead of a calendar,
it is larger than 10 MB, …); the last good copy stays shown meanwhile. *Refresh now* fetches at
once (at most once a minute). The switch turns a subscription off without removing it (see
[Showing and hiding calendars](#showing-and-hiding-calendars)); removing it changes nothing at the
source.

Good to know:

- The address is stored encrypted and never shown again (only its host), since many such
  addresses are secret.
- Published Google and Outlook calendars are themselves refreshed by Google and Microsoft only
  every few hours, so changes there reach Rave late. An Outlook or Microsoft 365 calendar can be
  shown this way today: in Outlook on the web, *Settings → Calendar → Shared calendars → Publish a
  calendar*, then subscribe to its ICS link.
- Only `https://` addresses on public hosts. A calendar on your own network (Radicale, Nextcloud
  at home) needs the administrator to allow its host in `CALENDAR_ALLOWED_PRIVATE_HOSTS` (see
  [Configuration](configuration.md)).
- Limits: 50 subscriptions per user, 10 MB and 20 000 events per calendar, 100 000 events over all
  subscriptions; events from a year back to two years ahead are kept. Times in a time zone Rave
  does not know are shown in UTC, with a note in the list.
- Not available in the public demo (it would fetch from other servers).

## When a sync fails

A subscription or a calendar account (CalDAV, Microsoft) that has not synced for 6 hours, or
has never synced, shows a yellow bar at the top of the calendar naming it and since when; one
that needs you to sign in again (a refused password, Microsoft asking for consent) shows at
once. *Details* or *Fix* opens its card in Settings → Accounts; a failing one can be dismissed
until it has worked and fails again. The bar goes by itself once the sync works. Contacts and
tasks have the same bar in their views. A Google calendar is there only when Google refuses the
account's sign-in (its password changed, or Rave's access was removed); other Google calendar
failures are not covered yet. *Sign in again* on the account's card, or on its Calendar, Tasks or
Contacts, brings all of them back with one sign-in (see
[Signing in again](other-accounts.md#sign-in-with-google--microsoft-oauth-20)).

## Calendar & contacts accounts (CalDAV/CardDAV: Nextcloud, iCloud, Fastmail, Radicale)

1. Settings → My account → **Accounts** → **+ Add** → *Calendar & contacts* → **CalDAV / CardDAV**
   (or *+ Add* in the *Accounts* section of Settings → Calendar or Contacts).
2. Choose the provider, enter your user name and an **app password** (see below), choose what to
   sync (*Calendars*, *Contacts* or both), and *Connect*.
   Rave looks up the account's calendars first; nothing is saved if that fails, and the dialog
   says why in words (wrong password, no CalDAV calendars at the address, a certificate the
   server does not trust, ...).
3. The account appears as a card among your connected accounts. Its calendars are listed with a
   checkbox to turn each one on or off and a colour; task lists and other calendars without events
   are left out; a calendar the server does not let you change is marked *read-only*. The events
   appear in the calendar within a few seconds, marked *From ‹account› · ‹calendar›*.
4. **New events** can go into any shown calendar you may change: pick it under *Calendar* in the
   event form (next to Rave's own and your Google calendars). **Edit** and **Delete** work as for
   Rave's own events, including *this occurrence*, *this and following* and *all occurrences* of a
   repeating event. The change is on the server at once; the provider's apps show it at their next
   sync.

Per provider:

- **iCloud**: the user name is your Apple Account email. Create an **app-specific password** at
  [account.apple.com](https://account.apple.com) → *Sign-In and Security* → *App-Specific
  Passwords* (two-factor authentication must be on; your normal Apple password does not work).
  The server is preset (`https://caldav.icloud.com`). iCloud keeps your calendars on another host
  of its own (`pNN-caldav.icloud.com`); Rave follows it there because it is under the same
  domain and over https. Reminders lists are not calendars; older ones come in as task lists
  with *Sync tasks* (see [Tasks (VTODO)](#tasks-vtodo)).
- **Fastmail**: the user name is your Fastmail address. Create an **app password** with calendar
  (CalDAV) access in *Settings → Privacy & Security → Manage app passwords and access*. The
  server is preset (`https://caldav.fastmail.com/dav/`).
- **Nextcloud**: enter your Nextcloud's address (`cloud.example.com`); Rave uses
  `https://cloud.example.com/remote.php/dav`. Create an **app password** in *Personal settings →
  Security → Devices & sessions → Create new app password* (the dialog links there). Nextcloud
  slows down logins after failed attempts from one address, which is your Rave server for all its
  users, so Rave stops trying after the first refusal (see below).
- **Radicale and Baïkal** (and other servers): enter the server's address, e.g.
  `https://dav.example.com/` or a calendar's own URL. Both Basic and Digest sign-in work (Baïkal
  has long defaulted to Digest). A server on your own network must be allowed by the administrator
  in `CALENDAR_ALLOWED_PRIVATE_HOSTS` (see [Configuration](configuration.md)); such a listed host
  may also use plain http.
- **Other**: enter the server's CalDAV address. If you only know your email address, *Find server*
  looks for it without sending your password anywhere (a known provider, the domain's
  `_caldavs._tcp` DNS record, or where `https://‹domain›/.well-known/caldav` points) and fills in
  what it found for you to check before you connect.

How it works and what to know:

- **Your password only goes to your server.** The account remembers the address you entered (and,
  for iCloud, its calendar host); every request goes there or is not made. A redirect or a
  calendar listed on another host is not followed, so a server cannot send your password
  elsewhere. Over https Rave signs in with Basic at once; over plain http (allowed private hosts
  only) it waits for the server to ask, and uses Digest when the server offers it.
- The address and the app password are stored encrypted and never shown again; the card shows the
  user name and the host.
- **Syncing** asks the server only for what changed (WebDAV sync, or the calendar's change tag and
  each event's tag where the server has no sync), every 15 minutes by default (15 minutes to once a
  day). *Sync now* runs at once, at most once a minute. A failed sync keeps the last copy and tries
  again after a minute, then less often; the card says what went wrong.
- **A refused password stops the account** (the card turns red and asks for a new app password):
  iCloud locks accounts and Nextcloud throttles the server's address after repeated failures, so
  Rave does not keep trying. Enter a new app password on the card to start again.
- Repeating events, moved and removed occurrences and time zones are read like subscriptions;
  events from a year back to two years ahead are kept and the window moves weekly. The calendars'
  own alarms are not used for Rave's notifications; set a reminder per calendar on the card. A
  reminder chosen in the event form of a new event is saved as an alarm in the event, for your
  other devices.

Changing events (two-way):

- **Only what you change is written.** Rave edits the event as the server has it, line by line:
  the title, times, place, description, meeting link, repetition or guests you changed, plus the
  revision number and modification time. Everything else (other apps' private properties, guests'
  answers, alarms, attachments) stays exactly as it was.
- **Repeating events**: *this occurrence* is stored in the same event as an exception (deleting
  one occurrence excludes it; it never deletes the series); *this and following* ends the series
  before the occurrence and starts a new one from it; *all occurrences* changes the series, and a
  moved occurrence moves the whole series by as much on its own clock, so a 09:00 meeting stays at
  09:00 across daylight saving. Excluded and changed occurrences move with it.
- **Changed elsewhere meanwhile** (in the provider's app, on your phone): Rave notices before
  writing, fetches the event again and makes your change on the new version. If it changes once
  more, Rave shows the new version and asks you to check it and try again; nothing is overwritten.
- New events are written in your browser's time zone with a description of the zone (some
  servers, iCloud among them, require it).
- **Meetings someone else organizes** cannot be changed (*Only the organizer can change this
  event*); you can remove them from your calendar. **Answering an invitation** that your server
  put into a calendar of yours (from the invitation mail's card) sets your answer in that event;
  a server that handles invitations itself (Nextcloud, iCloud, Fastmail) tells the organizer, and
  for others (Radicale, Baïkal) Rave also mails the reply. Guests you add to an event are written
  into it; a server that handles invitations sends them, and for one that does not (Radicale,
  Baïkal) Rave mails them itself (see [Invitations](#invitations)).
- Writes go only to the account's server, like everything else: a server that answers a change
  with a redirect is refused, not followed.
- Removing the account removes its calendars from Rave; nothing is deleted on the server.
- Limits: 100 calendars per account, 20 000 events per calendar, 50 MB of calendar data per
  account, events larger than 1 MB (big inline attachments) are skipped with a note, and 100 000
  events over all of a user's subscriptions and accounts. Accounts and subscriptions together:
  50 per user.
- Not available in the public demo (it would sign in to other servers).

### Contacts (CardDAV)

The same account can bring its **address books** into Rave's contacts, both ways:

1. Open the account's card and turn on **Sync contacts (CardDAV)**. Rave looks for the account's
   address books with the same user name and app password (iCloud's are on
   `contacts.icloud.com`, Fastmail's on `carddav.fastmail.com`: the same provider, so Rave may
   send the password there; others on the account's server, found through
   `/.well-known/carddav` and the account's principal). Nothing is saved if none are found, and
   the message says why. The card lists the address books with their number of contacts; one the
   server does not let you change is marked *read-only*. Each address book has its own switch: one turned off stays
   listed but is not synced, and its contacts leave Rave (nothing changes on the server); turned on
   again, it is synced at once, and its contacts come back as the same contacts: people in chats
   linked to them stay linked.
2. Every card with an email address becomes a contact: its name, the preferred address as the
   contact's address and the others as *more email addresses*, phone numbers, company and notes.
   Numbers and addresses keep their kind: *Mobile*, *Home*, *Work*, *Main*, *Home fax*,
   *Work fax*, *Fax*, *Pager* (the card's `TYPE`s; Apple's labels too) or a label of your own,
   shown after them, with an icon per kind (mobile, main number, fax, pager, work, home; a phone,
   an envelope or a pin when there is none). In the form each one has its own
   row with a choice of kind; a label of your own stays until you choose another kind.
   **Postal addresses** (with their kind, as numbers) and the **birthday** (with or without the
   year) are read and written too.
   A card's **photo** is shown for the contact, and for mail from any of its addresses (the
   message list on the phone, the conversation): photos inside the card (JPEG, PNG, GIF, WebP);
   a photo that is only a link is not fetched, so the server cannot see when you look at it.
   A card without an email address (a phone number, a name or a company is enough) is a contact
   of its own, found again by its card, never matched to another contact; groups (Apple's
   `KIND:group` cards) are not contacts. A contact you
   already had in Rave with the same address is linked to the card (its favourite mark and
   counts stay); an address that two cards share is shown once.
3. **Changes** in the contact form are written to the address book at once: only the name,
   addresses, phones, postal addresses, birthday, their kinds, company or notes you changed;
   photos, entries Rave does not show (beyond the limits below) and other apps' fields stay
   exactly as they were. Changed elsewhere meanwhile: Rave fetches the card
   again and makes your change on it; a second clash asks you to check and try again.
   **New contacts** go into an address book you choose in the form (*Save in*; the first one by
   default, or *Rave only*). **Deleting** a contact deletes the card on the server. Favourites
   and groups stay in Rave only (CardDAV has no favourite of its own): any contact can be starred,
   also one of a read-only address book, and the star stays through syncs and when the address
   book is switched off and on. Google's contacts are starred at Google too
   ([Google Contacts](contacts.md#google-contacts)).
4. Address books sync with the account's calendars (only what changed). A card deleted on the
   server removes its contact from Rave; a contact you had in Rave before goes back to being
   Rave's own, with its own details and the changes you made while it was linked. An address
   book never deletes another contact: a contact of Rave's own that cannot get its address back
   is merged into the one that has it. A refused password stops the whole account as above; other failures are shown on
   the card under *Contacts* and the calendars sync on.
5. **Turning Contacts off** (or removing the account) removes the account's contacts from Rave;
   contacts you had before are kept. Nothing changes on the server.

Limits: 50 address books per account, 20 000 cards per address book, 50 MB of cards per account.
Of a card Rave reads at most 50 email addresses, phone numbers and postal addresses each and a
note of 10,000 characters; what it does not read stays on the card when you edit the contact.

**Contacts only.** Leave *Calendars* unchecked when adding (or turn **Sync calendars (CalDAV)**
off on the card later) to use only the account's address books: its calendars are not looked
for, synced or kept (turning them off removes their events from Rave; nothing changes on the
server), and a server with address books but no calendars can be added too. Calendars, contacts or tasks
stay on; to stop them all, remove the account. With calendars off, a failure of the contacts sync is
the account's (the card turns red and retries less often).

### Tasks (VTODO)

The same account can bring its **task lists** into Rave's [Tasks](tasks.md) view, both ways:
turn on **Sync tasks** on the account's card (or tick *Tasks* when adding it). Rave takes the
calendar collections whose `supported-calendar-component-set` includes `VTODO` (a collection with
events and tasks is both a calendar and a task list). Each list has its own switch. Tasks sync
with the account's calendars (a `calendar-query` for VTODOs, only those whose etag changed are
fetched); changes are written at once with `If-Match`, only the fields you changed, and a clash
on the same field is shown as a conflict instead of overwriting either side.

Unlike contacts, tasks never leave Rave silently: a list switched off, deleted on the server, or
the account removed or its Tasks switched off keeps its tasks as a list of Rave's own ("*list*
(from *account*)") unless you choose to remove them from Rave. Nothing is deleted on the server.
A server that cannot be reached removes nothing. See [tasks](tasks.md#when-a-list-goes-away-tasks-are-kept).

Limits: 100 task lists per account, 20 000 tasks per list, 50 MB of tasks per account.

With Tasks on, *Calendars*, *Contacts* and *Tasks* can each be off as long as one stays on.

## Google calendars

Rave can show and edit the calendars, [tasks](tasks.md) and [contacts](contacts.md#google-contacts) of one or more Google
accounts (Settings → My account → Accounts, the Google account's card). Rave only calls Google;
it needs no public address.

Google requires each installation to have its own OAuth client:

1. In Google Cloud Console, create a project and enable the **Google Calendar API**. For Google
   Tasks enable the **Google Tasks API** too, for Google Contacts the **People API**, and for
   importing a Google Drive into Files the **Google Drive API**.
2. Configure the OAuth consent screen: *External*, and **publish** it. Add the scopes
   `https://www.googleapis.com/auth/calendar`, and for the switches you want to offer
   `https://www.googleapis.com/auth/tasks` (Tasks) and
   `https://www.googleapis.com/auth/contacts` (Contacts), and
   `https://www.googleapis.com/auth/drive.readonly` (importing a Drive into Files). Unpublished apps lose access after
   7 days; an unverified app shows a warning on consent, which is fine for your own server.
3. Create an OAuth client of type **Web application** with the redirect URI
   `https://<your host>/api/calendar/google/callback`.
4. Set in `.env`:

   ```
   GOOGLE_CLIENT_ID=...
   GOOGLE_CLIENT_SECRET=...
   GOOGLE_REDIRECT_URI=https://<your host>/api/calendar/google/callback
   ```

   All three are needed, and the redirect URI must be https with a host (or http to
   `localhost`). If one is missing or the URI is wrong (`https:///api/...` when `RAVE_DOMAIN` is
   empty), neither Google calendars nor *Sign in with Google* for mail is offered: Rave logs a
   warning at start naming the missing variable or the problem, and administrators see the
   reason under Settings → Status, *Sign in with Google / Microsoft* (see
   [other accounts](other-accounts.md#sign-in-with-google--microsoft-oauth-20)).

What else the same client offers (Google Tasks and Contacts, which Google asks for only when
used, and importing a Google Drive into Files): [Google accounts](other-accounts.md#google-tasks-contacts-and-drive).

Google Workspace accounts may need the admin to trust the client under Security → API controls.
Refresh tokens are stored encrypted in the user's database.

## Outlook.com and Microsoft 365 calendars

For a connected **Microsoft** account (Outlook.com, Hotmail, Live or Microsoft 365, signed in with
*Sign in with Microsoft*), Rave shows and changes its calendars through Microsoft Graph.

1. Settings → My account → **Accounts** → open the Microsoft account's card → turn **Calendar** on.
2. Microsoft asks you to sign in once more and to allow Rave to *read and write your calendars*
   (the mail permissions you gave before are kept). Sign in as the same account: another account
   is refused. On a server without its own Microsoft app this is a sign-in with a code, shown on
   the card (see [Other accounts](other-accounts.md#microsoft-without-your-own-app-sign-in-with-a-code)).
3. Back in Rave the card lists the account's calendars with a checkbox to turn each one on or off
   and a colour; the default calendar is marked *primary*, calendars Outlook does not let you
   change (birthdays, holidays, calendars shared with you read-only) *read-only*. The events
   appear within a few seconds, marked *From ‹account› · ‹calendar›*.
4. **New events** can go into any shown calendar you may change (*Calendar* in the event form).
   **Edit** and **Delete** work as for Rave's own events, with *this occurrence*, *this and
   following* and *all occurrences* for repeating ones.

How it works and what to know:

- **No second password or token.** The calendar uses the account's own sign-in: Rave asks
  Microsoft for a calendar token with the refresh token it already keeps for mail. A new refresh
  token from Microsoft is stored for the account, so mail and calendar keep working with it.
- **Calendar access refused** (the permission was never given, was withdrawn, or an administrator
  must approve it first): the calendar stops and the card says so with a *Sign in* button. **Mail
  is not affected.**
- **Syncing** every 10 minutes asks only for what changed (Graph delta queries) in a window from a
  year back to two years ahead; *Sync now* runs at once, at most once a minute. If Graph asks Rave
  to slow down, it waits as long as asked. A failed sync keeps the last copy and tries again after
  a minute, then less often (up to 30 minutes).
- **Repeating events** come from Outlook already expanded; Rave remembers each series' rule, so the
  event shows how it repeats and *this / following / all* work:
  - *this occurrence* changes or deletes only that occurrence;
  - *all occurrences* changes the series; a moved occurrence moves the series by as much, on the
    wall clock, so 09:00 stays 09:00 across daylight saving;
  - *this and following*: Outlook cannot split a series, so Rave ends the series the day before
    and creates a new one from this occurrence with the same title, text, place, guests and
    reminder. A **Teams meeting** in the new series gets a new Teams meeting (a new join link);
    the guests receive invitations for the new series.
- **Repetitions Outlook cannot express** are refused with the reason before anything is sent: a
  daily repetition limited to some weekdays, a monthly one on the last or several days of the
  month, the fifth weekday of a month, a yearly one in several months.
- **Only what you change is sent.** Changing the title sends only the title; the description is
  sent only when you change it (as plain text), so a Teams meeting's join information stays.
- **Meetings someone else organizes** cannot be edited. The event shows **Yes / Maybe / No**;
  your answer goes to the organizer. Deleting such a meeting declines it (the organizer is told).
  Answering an occurrence of a repeating meeting answers the whole series.
- **Teams and other online meetings**: the event shows *Join meeting* with the meeting's link
  (https links only).
- **Reminders**: an event's Outlook reminder (on, and how long before) is pushed like Google's;
  the reminder chosen in the event form is saved in Outlook.
- Times are written in your browser's time zone under its Windows name (Outlook's), e.g.
  Europe/Stockholm as *W. Europe Standard Time*. A repeating event in a zone without a Windows
  equivalent is refused; single events are then written in UTC.
- Removing the account, or turning Calendar off, removes its calendars from Rave; nothing changes
  in Outlook, and the calendar permission stays granted at Microsoft until you remove it in your
  Microsoft account (*Privacy → Apps and services*) or the administrator does.
- Requires Microsoft sign-in set up on the server with the **Calendars.ReadWrite** permission
  (see [Other accounts](other-accounts.md#sign-in-with-google--microsoft-oauth-20)). **Work and
  school accounts:** many organizations let users allow calendar access themselves; others
  require an **administrator's consent** for the app first (Microsoft then shows *Need admin
  approval*). The administrator grants it once for everyone in Microsoft Entra admin center →
  Enterprise applications → the app → Permissions → *Grant admin consent*.
- Not available in the public demo.

## Coming next

More calendar work is on the [roadmap](https://rave.sensnology.se/roadmap).

