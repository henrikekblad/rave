//! What organisers and participants do with a poll: make and change it,
//! invite people, answer, comment, pick the time (or let the poll pick it,
//! [`super::auto_choice`]), reopen and close it.
//!
//! A participant is reached by a reference `<id>.<token>` (a personal
//! link, or the edit token a voter with the link gets back and their
//! browser keeps), checked against the token's hash in the organiser's
//! database, or, signed in to this server, by their data directory. One
//! participant's token never reaches another's row ([`find`]).
//!
//! Mail goes out from the poll calendar's organizer identity through the
//! organiser's outbox, as a booking page's does (`booking::mail`): the
//! invitations with their personal links, the reminders, the address
//! confirmations (with none of the voter's words), and the picked time as
//! an iTIP invitation to every participant with an address. While Rave
//! keeps no mail login of the organiser, it waits for their next sign-in.
//! A participant's mails are in the language they last answered in on the
//! page, else the organiser's; the organiser's own, in theirs
//! (`crate::mail_text`).

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::store::{self, Participant, Poll, PollFields, PollOption};
use super::{Answer, Audience, Voter, codes};
use crate::auth::session::SessionState;
use crate::booking::flow::FlowError;
use crate::booking::mail::{self, Sending, Words};
use crate::booking::{self as bk, limits};
use crate::db;
use crate::mail_text::{self, Texts};
use rave_app::Services;

/// Why something was refused.
#[derive(Debug, Clone, PartialEq)]
pub enum PollError {
    NotFound,
    BadToken,
    Closed,
    Busy,
    NotInvited,
    PublicOff,
    Invalid(&'static str),
    TooMany,
    Db(String),
}

impl From<db::DbError> for PollError {
    fn from(e: db::DbError) -> Self {
        PollError::Db(e.to_string())
    }
}

impl From<FlowError> for PollError {
    fn from(e: FlowError) -> Self {
        match e {
            FlowError::Invalid(f) => PollError::Invalid(f),
            FlowError::Db(s) => PollError::Db(s),
            other => PollError::Db(format!("{other:?}")),
        }
    }
}

impl PollError {
    pub fn code(&self) -> &'static str {
        match self {
            PollError::NotFound => codes::NOT_FOUND,
            PollError::BadToken => codes::BAD_TOKEN,
            PollError::Closed => codes::CLOSED,
            PollError::Busy => codes::BUSY,
            PollError::NotInvited => codes::NOT_INVITED,
            PollError::PublicOff => codes::PUBLIC_OFF,
            PollError::Invalid(_) => codes::INVALID,
            PollError::TooMany => codes::TOO_MANY,
            PollError::Db(_) => "INTERNAL_ERROR",
        }
    }
}

type R<T> = Result<T, PollError>;

fn now() -> i64 {
    Utc::now().timestamp()
}

fn at(t: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(t, 0).unwrap_or_default()
}

async fn server<T: Send + 'static>(services: &Services, f: impl FnOnce(&Connection) -> db::DbResult<T> + Send + 'static) -> R<T> {
    db::server::with_server_db(&services.server_db, f).await.map_err(PollError::from)
}

async fn owner_db<T: Send + 'static>(services: &Services, owner: &str, f: impl FnOnce(&Connection) -> R<T> + Send + 'static) -> R<T> {
    match db::pool::with_user_db(&services.db_pool_manager, owner, move |c| Ok::<_, db::DbError>(f(c))).await {
        Ok(r) => r,
        Err(e) => Err(PollError::from(e)),
    }
}

/// Whether people who are not users of this server may take part: as for
/// booking pages (`CALENDAR_PUBLIC_PAGES`, and a public address for the
/// links in mails).
pub fn public_on(services: &Services) -> bool {
    crate::booking::flow::public_on(services)
}

/// A poll reached from its slug: its organiser and the poll as it is now.
#[derive(Debug, Clone)]
pub struct Reached {
    pub owner_hash: String,
    pub owner_login: String,
    pub poll: Poll,
}

/// The poll with this slug: polls on (never in the demo), the slug of the
/// right shape and known, its organiser active. Anything else is
/// [`PollError::NotFound`].
pub async fn resolve(services: &Services, slug: &str) -> R<Reached> {
    if services.config.demo.mode || !bk::token_shape_ok(slug, bk::SLUG_LEN) {
        return Err(PollError::NotFound);
    }
    let s = slug.to_string();
    let Some((owner_hash, owner_login)) = server(services, move |c| store::owner_of(c, &s)).await? else { return Err(PollError::NotFound) };
    if !crate::calendar::sharing::owner_usable(&crate::calendar::sharing::Env::of(services), &owner_hash).await {
        return Err(PollError::NotFound);
    }
    let s = slug.to_string();
    match owner_db(services, &owner_hash, move |c| Ok(store::poll_by_slug(c, &s)?)).await? {
        Some(poll) => Ok(Reached { owner_hash, owner_login, poll }),
        None => {
            // Its calendar was deleted: the address goes too.
            let (s, o) = (slug.to_string(), owner_hash.clone());
            let _ = server(services, move |c| store::remove_link(c, &s, &o)).await;
            Err(PollError::NotFound)
        }
    }
}

/// The organiser's poll `id`, reached as a visitor's would be.
pub async fn own(services: &Services, session: &SessionState, id: i64) -> R<Reached> {
    let poll = owner_db(services, &session.user_hash, move |c| Ok(store::poll(c, id)?)).await?.ok_or(PollError::NotFound)?;
    Ok(Reached { owner_hash: session.user_hash.clone(), owner_login: session.email.clone(), poll })
}

/// Who is taking part.
#[derive(Debug, Clone)]
pub enum Who {
    /// Someone with a personal link or an edit token (`<id>.<token>`), or
    /// (`None`) someone with the link who has not answered yet.
    Link(Option<(i64, String)>),
    /// A user signed in to this server (their name for a first answer).
    User { hash: String, login: String, name: String },
}

/// The caller's row: by their token (checked against that row only), or the
/// signed-in user's. `Ok(None)`: no row yet.
fn find(c: &Connection, poll: &Poll, who: &Who) -> R<Option<Participant>> {
    match who {
        Who::Link(None) => Ok(None),
        Who::Link(Some((id, token))) => {
            let p = store::participant(c, poll.id, *id)?.ok_or(PollError::BadToken)?;
            if !p.token_hash.as_deref().is_some_and(|h| bk::token_matches(token, h)) {
                return Err(PollError::BadToken);
            }
            Ok(Some(p))
        }
        Who::User { hash, .. } => Ok(store::participant_of_user(c, poll.id, hash)?),
    }
}

// ---------------------------------------------------------------------------
// Views
// ---------------------------------------------------------------------------

/// An option with its answers counted.
#[derive(Debug, Clone, Serialize)]
pub struct OptionView {
    pub id: i64,
    #[serde(serialize_with = "bk::ser_utc")]
    pub start: DateTime<Utc>,
    #[serde(serialize_with = "bk::ser_utc")]
    pub end: DateTime<Utc>,
    pub yes: usize,
    pub maybe: usize,
    pub no: usize,
}

/// Another participant as participants see them: a name and answers.
#[derive(Debug, Clone, Serialize)]
pub struct ParticipantView {
    pub id: i64,
    pub name: String,
    pub answers: HashMap<i64, Answer>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CommentView {
    pub id: i64,
    pub name: String,
    /// Written by the organiser.
    pub organizer: bool,
    pub body: String,
    pub at: i64,
}

/// The caller's own row.
#[derive(Debug, Clone, Serialize)]
pub struct MeView {
    pub id: i64,
    pub name: String,
    pub answers: HashMap<i64, Answer>,
    pub answered: bool,
    pub invited: bool,
    /// Their address (where the invitation goes), once confirmed.
    pub email: Option<String>,
    /// An address is waiting for its confirmation.
    pub email_pending: bool,
    /// A signed-in user's Yes times are held as tentative.
    pub hold: bool,
    pub user: bool,
}

/// A poll as a participant sees it.
#[derive(Debug, Clone, Serialize)]
pub struct PollView {
    pub slug: String,
    pub title: String,
    pub description: String,
    pub location: String,
    /// The organiser's name (their identity's), else their login.
    pub organizer: String,
    pub time_zone: String,
    pub audience: Audience,
    pub status: String,
    pub deadline: Option<i64>,
    pub show_votes: bool,
    pub chosen: Option<i64>,
    pub options: Vec<OptionView>,
    /// Everyone's names and answers, when the poll shows them (else empty).
    pub participants: Vec<ParticipantView>,
    /// How many have answered.
    pub answered: usize,
    pub comments: Vec<CommentView>,
    pub me: Option<MeView>,
    /// The options that overlap the signed-in user's own busy times.
    pub busy: Vec<i64>,
    pub signed_in: bool,
    /// The caller may answer now.
    pub may_vote: bool,
    /// Someone with the link may take part without signing in.
    pub public: bool,
}

fn option_views(options: &[PollOption], answers: &HashMap<i64, HashMap<i64, Answer>>) -> Vec<OptionView> {
    options
        .iter()
        .map(|o| {
            let count = |a: Answer| answers.values().filter(|m| m.get(&o.id) == Some(&a)).count();
            OptionView { id: o.id, start: at(o.start_at), end: at(o.end_at), yes: count(Answer::Yes), maybe: count(Answer::Maybe), no: count(Answer::No) }
        })
        .collect()
}

fn organizer_name(c: &Connection, poll: &Poll, owner_login: &str) -> String {
    crate::calendar::scheduling::deliver::organizer_for(c, poll.calendar_id, owner_login)
        .map(|s| s.name)
        .ok()
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| owner_login.to_string())
}

fn comment_views(c: &Connection, poll: &Poll, participants: &[Participant], organizer: &str) -> R<Vec<CommentView>> {
    Ok(store::comments(c, poll.id)?
        .into_iter()
        .map(|m| {
            let name = match m.participant_id {
                None => organizer.to_string(),
                Some(p) => participants.iter().find(|x| x.id == p).map(|x| x.name.clone()).unwrap_or_default(),
            };
            CommentView { id: m.id, name, organizer: m.participant_id.is_none(), body: m.body, at: m.created_at }
        })
        .collect())
}

/// The view of `poll` for the participant `me` (none: someone who has not
/// answered yet), in the organiser's database.
fn view_in(c: &Connection, poll: &Poll, owner_login: &str, me: Option<i64>, public: bool, signed_in: bool) -> R<PollView> {
    let options = store::options(c, poll.id)?;
    let participants = store::participants(c, poll.id)?;
    let answers = store::answers(c, poll.id)?;
    let organizer = organizer_name(c, poll, owner_login);
    let comments = comment_views(c, poll, &participants, &organizer)?;
    let mine = me.and_then(|id| participants.iter().find(|p| p.id == id));
    let me_view = mine.map(|p| MeView {
        id: p.id,
        name: p.name.clone(),
        answers: answers.get(&p.id).cloned().unwrap_or_default(),
        answered: p.answered_at.is_some(),
        invited: p.invited,
        email: p.email.clone(),
        email_pending: p.email_pending.is_some(),
        hold: p.hold,
        user: p.user_hash.is_some(),
    });
    let shown = if poll.show_votes {
        participants
            .iter()
            .filter(|p| p.answered_at.is_some())
            .map(|p| ParticipantView { id: p.id, name: p.name.clone(), answers: answers.get(&p.id).cloned().unwrap_or_default() })
            .collect()
    } else {
        Vec::new()
    };
    let voting = poll.voting(now());
    let may_vote = voting && (mine.is_some() || (poll.audience == Audience::Link && (public || signed_in)));
    Ok(PollView {
        slug: poll.slug.clone(),
        title: poll.title.clone(),
        description: poll.description.clone(),
        location: poll.location.clone(),
        organizer,
        time_zone: poll.time_zone.clone(),
        audience: poll.audience,
        status: if poll.status == "open" && !voting { "closed".into() } else { poll.status.clone() },
        deadline: poll.deadline,
        show_votes: poll.show_votes,
        chosen: poll.chosen_option,
        options: option_views(&options, &answers),
        participants: shown,
        answered: participants.iter().filter(|p| p.answered_at.is_some()).count(),
        comments,
        me: me_view,
        busy: Vec::new(),
        signed_in,
        may_vote,
        public,
    })
}

/// The poll as `who` sees it. Only the people invited see an invited-only
/// poll ([`PollError::NotInvited`] for anyone else).
pub async fn view(services: &Services, reached: &Reached, who: &Who) -> R<PollView> {
    let (poll, who_c, login, public) = (reached.poll.clone(), who.clone(), reached.owner_login.clone(), public_on(services));
    let signed_in = matches!(who, Who::User { .. });
    let mut v = owner_db(services, &reached.owner_hash, move |c| {
        let me = find(c, &poll, &who_c)?;
        if me.is_none() && poll.audience == Audience::Invited {
            return Err(PollError::NotInvited);
        }
        if me.is_none() && !signed_in && !public {
            return Err(PollError::PublicOff);
        }
        view_in(c, &poll, &login, me.map(|p| p.id), public, signed_in)
    })
    .await?;
    if let Who::User { hash, .. } = who {
        v.busy = my_busy(services, hash, &reached.poll.slug, &v.options).await;
    }
    Ok(v)
}

/// The options that overlap the user's own busy times (all their calendars,
/// their holds of this poll apart), read in their own database: only the
/// options' ids leave it.
async fn my_busy(services: &Services, user_hash: &str, slug: &str, options: &[OptionView]) -> Vec<i64> {
    let (Some(from), Some(to)) = (options.iter().map(|o| o.start).min(), options.iter().map(|o| o.end).max()) else { return Vec::new() };
    let slug = slug.to_string();
    let opts: Vec<_> = options.iter().map(|o| (o.id, o.start, o.end)).collect();
    let busy = db::pool::with_user_db(&services.db_pool_manager, user_hash, move |c| {
        let ignore: Vec<String> = store::holds(c, &slug)?.into_iter().map(|(id, _)| id).collect();
        let calendar = db::calendars::resolve(c, None).unwrap_or(1);
        crate::booking::busy::for_host(c, calendar, true, &ignore, from, to)
    })
    .await;
    match busy {
        Ok(busy) => opts.into_iter().filter(|(_, s, e)| busy.iter().any(|(bs, be)| bs < e && be > s)).map(|(id, _, _)| id).collect(),
        Err(e) => {
            tracing::warn!(error = %e, "Poll: reading the voter's busy times failed");
            Vec::new()
        }
    }
}

// ---------------------------------------------------------------------------
// The organiser's side
// ---------------------------------------------------------------------------

/// A time as the form sends it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptionInput {
    pub start: String,
    pub end: String,
}

/// A poll as the form sends it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PollInput {
    pub calendar_id: i64,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub time_zone: Option<String>,
    #[serde(default)]
    pub audience: Option<String>,
    #[serde(default = "yes")]
    pub show_votes: bool,
    #[serde(default)]
    pub deadline: Option<String>,
    #[serde(default)]
    pub auto_pick: bool,
    pub options: Vec<OptionInput>,
}

fn yes() -> bool {
    true
}

fn instant(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s.trim()).ok().map(|t| t.with_timezone(&Utc))
}

fn one_line(s: &str, max: usize) -> String {
    crate::booking::flow::clean_name(s).chars().take(max).collect()
}

/// The fields and times of a poll from the form, checked; `zone`: the
/// organiser's, when the form names none.
pub fn checked(input: PollInput, zone: &str, now: i64) -> R<(PollFields, Vec<(i64, i64)>)> {
    let title = input.title.trim().to_string();
    if title.is_empty() || title.chars().count() > 100 || title.chars().any(char::is_control) {
        return Err(PollError::Invalid("title"));
    }
    if input.description.chars().count() > 2000 {
        return Err(PollError::Invalid("description"));
    }
    let description = crate::booking::flow::clean(&input.description, 2000);
    if input.location.chars().count() > 200 {
        return Err(PollError::Invalid("location"));
    }
    let location = one_line(&input.location, 200);
    let time_zone = match input.time_zone.as_deref().map(str::trim).filter(|z| !z.is_empty()) {
        Some(z) if z.parse::<chrono_tz::Tz>().is_ok() => z.to_string(),
        Some(_) => return Err(PollError::Invalid("time_zone")),
        None => zone.to_string(),
    };
    let audience = match input.audience.as_deref() {
        None => Audience::Link,
        Some(a) => Audience::parse(a).ok_or(PollError::Invalid("audience"))?,
    };
    let latest = now + super::MAX_AHEAD_DAYS * 86_400;
    let deadline = match input.deadline.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => {
            let d = instant(d).ok_or(PollError::Invalid("deadline"))?.timestamp();
            if d > latest {
                return Err(PollError::Invalid("deadline"));
            }
            Some(d)
        }
        None => None,
    };
    if input.options.is_empty() || input.options.len() > super::MAX_OPTIONS {
        return Err(PollError::Invalid("options"));
    }
    let mut times: Vec<(i64, i64)> = Vec::new();
    for o in &input.options {
        let (Some(s), Some(e)) = (instant(&o.start), instant(&o.end)) else { return Err(PollError::Invalid("options")) };
        let (s, e) = (s.timestamp(), e.timestamp());
        if e <= s || e - s > super::MAX_OPTION_MINUTES * 60 || s > latest {
            return Err(PollError::Invalid("options"));
        }
        if !times.contains(&(s, e)) {
            times.push((s, e));
        }
    }
    times.sort_unstable();
    Ok((
        PollFields { calendar_id: input.calendar_id, title, description, location, time_zone, audience, show_votes: input.show_votes, deadline, auto_pick: input.auto_pick },
        times,
    ))
}

/// A participant as the organiser sees them.
#[derive(Debug, Clone, Serialize)]
pub struct OwnerParticipant {
    pub id: i64,
    pub name: String,
    pub email: Option<String>,
    /// An address typed with the link is waiting for its confirmation.
    pub email_pending: bool,
    pub invited: bool,
    pub required: bool,
    /// A user of this server (their login).
    pub user_login: Option<String>,
    pub answered_at: Option<i64>,
    pub answers: HashMap<i64, Answer>,
}

/// A poll as its organiser sees it, with its address (path below the app).
#[derive(Debug, Clone, Serialize)]
pub struct OwnerPoll {
    #[serde(flatten)]
    pub poll: Poll,
    pub path: String,
    /// The event the picked time became, while it is there.
    pub event_id: Option<String>,
    pub options: Vec<OptionView>,
    pub participants: Vec<OwnerParticipant>,
    pub comments: Vec<CommentView>,
}

fn owner_view_in(c: &Connection, poll: &Poll, owner_login: &str) -> R<OwnerPoll> {
    let options = store::options(c, poll.id)?;
    let participants = store::participants(c, poll.id)?;
    let answers = store::answers(c, poll.id)?;
    let organizer = organizer_name(c, poll, owner_login);
    let comments = comment_views(c, poll, &participants, &organizer)?;
    let event_id = poll.event_id.clone().filter(|e| crate::booking::store::event_exists(c, e).unwrap_or(false));
    Ok(OwnerPoll {
        poll: poll.clone(),
        path: format!("/p/{}", poll.slug),
        event_id,
        options: option_views(&options, &answers),
        participants: participants
            .iter()
            .map(|p| OwnerParticipant {
                id: p.id,
                name: p.name.clone(),
                email: p.email.clone(),
                email_pending: p.email_pending.is_some(),
                invited: p.invited,
                required: p.required,
                user_login: p.user_login.clone(),
                answered_at: p.answered_at,
                answers: answers.get(&p.id).cloned().unwrap_or_default(),
            })
            .collect(),
        comments,
    })
}

/// The organiser's poll `id` with everything in it.
pub async fn owner_view(services: &Services, session: &SessionState, id: i64) -> R<OwnerPoll> {
    let login = session.email.clone();
    owner_db(services, &session.user_hash, move |c| {
        let poll = store::poll(c, id)?.ok_or(PollError::NotFound)?;
        owner_view_in(c, &poll, &login)
    })
    .await
}

/// A poll in the organiser's list.
#[derive(Debug, Clone, Serialize)]
pub struct PollSummary {
    #[serde(flatten)]
    pub poll: Poll,
    pub path: String,
    pub options: usize,
    pub participants: usize,
    pub answered: usize,
    /// The time picked, once one is.
    pub picked: Option<Picked>,
    /// Voting is over (ended by hand or at the deadline) without a time
    /// while one of its times is still ahead: the organiser has a time to
    /// pick, and the calendar's overview marks the poll.
    pub waiting: bool,
}

/// A poll's time picked, as its list shows it.
#[derive(Debug, Clone, Serialize)]
pub struct Picked {
    #[serde(serialize_with = "bk::ser_utc")]
    pub start: DateTime<Utc>,
    #[serde(serialize_with = "bk::ser_utc")]
    pub end: DateTime<Utc>,
}

/// Whether a poll waits for its organiser to pick a time at `now` (see [`PollSummary::waiting`]).
pub fn waiting(poll: &Poll, options: &[PollOption], now: i64) -> bool {
    poll.status != "decided" && !poll.voting(now) && options.iter().any(|o| o.start_at > now)
}

pub async fn list(services: &Services, owner_hash: &str) -> R<Vec<PollSummary>> {
    owner_db(services, owner_hash, move |c| {
        let mut out = Vec::new();
        let t = now();
        for poll in store::polls(c)? {
            let participants = store::participants(c, poll.id)?;
            let options = store::options(c, poll.id)?;
            let picked = if poll.status == "decided" { poll.chosen_option } else { None }
                .and_then(|id| options.iter().find(|o| o.id == id))
                .map(|o| Picked { start: at(o.start_at), end: at(o.end_at) });
            out.push(PollSummary {
                path: format!("/p/{}", poll.slug),
                options: options.len(),
                participants: participants.len(),
                answered: participants.iter().filter(|p| p.answered_at.is_some()).count(),
                waiting: waiting(&poll, &options, t),
                picked,
                poll,
            });
        }
        Ok(out)
    })
    .await
}

fn due_of(c: &Connection, poll: &Poll) -> R<i64> {
    let last_end = store::options(c, poll.id)?.iter().map(|o| o.end_at).max();
    Ok(super::next_due(poll.status == "open", poll.deadline, poll.reminded_at.is_some(), poll.created_at, last_end))
}

/// Tell the sweep when to look at the poll next.
async fn refresh_due(services: &Services, reached: &Reached) {
    let id = reached.poll.id;
    let due = owner_db(services, &reached.owner_hash, move |c| match store::poll(c, id)? {
        Some(p) => Ok(Some(due_of(c, &p)?)),
        None => Ok(None),
    })
    .await;
    if let Ok(Some(due)) = due {
        let (slug, owner) = (reached.poll.slug.clone(), reached.owner_hash.clone());
        if let Err(e) = server(services, move |c| store::set_due(c, &slug, &owner, due)).await {
            tracing::warn!(error = ?e, "Poll: noting when to look at it next failed");
        }
    }
}

/// Make a poll in one of the organiser's calendars.
pub async fn create(services: &Services, session: &SessionState, input: PollInput) -> R<OwnerPoll> {
    let slug = bk::token(16);
    let (s, login) = (slug.clone(), session.email.clone());
    let (poll, due) = owner_db(services, &session.user_hash, move |c| {
        let zone = crate::calendar::freebusy::owner_zone(c).name().to_string();
        let now = now();
        let (fields, times) = checked(input, &zone, now)?;
        if !crate::booking::store::own_calendar(c, fields.calendar_id)? {
            return Err(PollError::Invalid("calendar_id"));
        }
        db::write_atomic(c, |c| {
            if store::count_polls(c)? >= super::MAX_POLLS {
                return Err(PollError::TooMany);
            }
            let poll = store::insert_poll(c, &s, &fields, now)?;
            store::set_options(c, poll.id, &times)?;
            let due = due_of(c, &poll)?;
            Ok((owner_view_in(c, &poll, &login)?, due))
        })
    })
    .await?;
    let (hash, login, now) = (session.user_hash.clone(), session.email.clone(), now());
    if let Err(e) = server(services, move |c| store::add_link(c, &slug, &hash, &login, due, now)).await {
        let id = poll.poll.id;
        let _ = owner_db(services, &session.user_hash, move |c| Ok(store::delete_poll(c, id)?)).await;
        return Err(e);
    }
    Ok(poll)
}

/// Change a poll (all of it, as the form has it). Times kept keep their
/// answers; times removed go with theirs. A poll whose time is picked is
/// reopened first.
pub async fn update(services: &Services, session: &SessionState, id: i64, input: PollInput) -> R<OwnerPoll> {
    let reached = own(services, session, id).await?;
    owner_db(services, &session.user_hash, move |c| {
        let zone = crate::calendar::freebusy::owner_zone(c).name().to_string();
        let (fields, times) = checked(input, &zone, now())?;
        if !crate::booking::store::own_calendar(c, fields.calendar_id)? {
            return Err(PollError::Invalid("calendar_id"));
        }
        db::write_atomic(c, |c| {
            let poll = store::poll(c, id)?.ok_or(PollError::NotFound)?;
            if poll.status == "decided" {
                return Err(PollError::Closed);
            }
            store::update_poll(c, id, &fields, now())?;
            store::set_options(c, id, &times)?;
            Ok(())
        })
    })
    .await?;
    let reached = Reached { poll: own(services, session, id).await?.poll, ..reached };
    resync_holds(services, &reached).await;
    auto_pick(services, &reached, false).await;
    refresh_due(services, &reached).await;
    owner_view(services, session, id).await
}

/// Delete a poll: its address stops answering; the event of a picked time
/// stays in the calendar; the participants' holds go.
pub async fn delete(services: &Services, session: &SessionState, id: i64) -> R<()> {
    let reached = own(services, session, id).await?;
    let holders = holders(services, &reached).await;
    owner_db(services, &session.user_hash, move |c| Ok(store::delete_poll(c, id)?)).await?;
    let (slug, hash) = (reached.poll.slug.clone(), session.user_hash.clone());
    server(services, move |c| store::remove_link(c, &slug, &hash)).await?;
    for (user, _) in holders {
        sync_holds(services, &user, &reached.poll, &[]).await;
    }
    Ok(())
}

/// Someone to invite.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InviteInput {
    #[serde(default)]
    pub name: String,
    pub email: String,
    #[serde(default = "yes")]
    pub required: bool,
}

/// The links of a poll's mails.
struct Links {
    base: String,
    slug: String,
}

impl Links {
    fn new(services: &Services, slug: &str) -> Links {
        Links { base: services.config.public_url().unwrap_or_default(), slug: slug.to_string() }
    }

    fn page(&self) -> String {
        format!("{}/p/{}", self.base, self.slug)
    }

    /// A personal link (its token in the fragment: never in a request line
    /// or a referrer).
    fn personal(&self, id: i64, token: &str) -> String {
        format!("{}/p/{}#k={id}.{token}", self.base, self.slug)
    }

    fn confirm(&self, id: i64, token: &str) -> String {
        format!("{}/p/{}#c={id}.{token}", self.base, self.slug)
    }
}

fn zone_of(poll: &Poll) -> chrono_tz::Tz {
    poll.time_zone.parse().unwrap_or(chrono_tz::UTC)
}

fn deadline_text(poll: &Poll, tx: &Texts) -> String {
    match poll.deadline {
        Some(d) => format!("\r\n{}\r\n", tx.get("poll.answerBy", &[("when", &tx.at(at(d), zone_of(poll)))])),
        None => String::new(),
    }
}

/// The mail with a personal link (`reminder`: again, before the
/// deadline), in `tx`'s language: (subject, text).
fn invitation_text(poll: &Poll, organizer: &str, name: &str, link: &str, reminder: bool, tx: &Texts) -> (String, String) {
    let (subject, first) = if reminder { ("poll.subject.reminder", "poll.reminder") } else { ("poll.subject.invite", "poll.invite") };
    let first = tx.get(first, &[("organizer", organizer), ("title", &poll.title)]);
    let text = format!("{}\r\n\r\n{first}\r\n\r\n{link}\r\n{}\r\n{}\r\n", tx.hello(Some(name)), deadline_text(poll, tx), tx.raw("poll.personal"));
    (tx.titled(subject, &poll.title), text)
}

/// What the participants' mails about the picked time say, each in their
/// language (`langs`: their addresses and kept languages), else the
/// organiser's (`owner_lang`).
fn wording_by_language(langs: &[(String, Option<String>)], owner_lang: &str, words: impl Fn(&Texts) -> Words) -> mail::Wording {
    let owner = Texts::new(owner_lang);
    let mut groups: Vec<(Texts, Vec<String>)> = Vec::new();
    for (email, lang) in langs {
        let tx = Texts::kept_or(lang.as_deref(), owner_lang);
        if tx == owner {
            continue;
        }
        match groups.iter_mut().find(|(g, _)| *g == tx) {
            Some((_, to)) => to.push(email.clone()),
            None => groups.push((tx, vec![email.clone()])),
        }
    }
    mail::Wording { words: words(&owner), own: groups.into_iter().map(|(tx, to)| (to, words(&tx))).collect() }
}

/// The participants' addresses (lower case) with their kept languages.
fn languages_of(c: &Connection, poll: i64) -> R<Vec<(String, Option<String>)>> {
    Ok(store::participants(c, poll)?.into_iter().filter_map(|p| p.email.map(|e| (e.to_lowercase(), p.language))).collect())
}

/// Invite someone by address (a login of this server takes part as that
/// user too); they get a personal link by mail.
pub async fn invite(services: &Services, session: &SessionState, id: i64, input: InviteInput) -> R<OwnerParticipant> {
    let reached = own(services, session, id).await?;
    if !reached.poll.voting(now()) {
        return Err(PollError::Closed);
    }
    let email = input.email.trim().to_lowercase();
    if !crate::calendar::scheduling::plain_address(&email) {
        return Err(PollError::Invalid("email"));
    }
    let mut name = one_line(&input.name, 100);
    if name.is_empty() {
        name = email.split('@').next().unwrap_or_default().to_string();
    }
    let e = email.clone();
    let user = server(services, move |c| {
        let Some((hash, login)) = crate::calendar::sharing::member_candidate(c, &e)? else { return Ok(None) };
        if rave_db::sharing::on_custom_server(c, &hash)? {
            return Ok(None);
        }
        Ok(Some((hash, login.to_lowercase())))
    })
    .await?;
    if user.is_none() && !public_on(services) {
        return Err(PollError::PublicOff);
    }
    if user.as_ref().is_some_and(|(h, _)| *h == session.user_hash) {
        return Err(PollError::Invalid("email"));
    }
    let token = bk::token(32);
    let links = Links::new(services, &reached.poll.slug);
    let (login, poll) = (session.email.clone(), reached.poll.clone());
    // Nobody invited has opened the page yet: the organiser's language.
    let tx = Texts::new(mail_text::owner_lang(services, &session.user_hash).await);
    let (pid, mail_id) = owner_db(services, &session.user_hash, move |c| {
        db::write_atomic(c, |c| {
            if store::count_participants(c, poll.id)? >= super::MAX_PARTICIPANTS {
                return Err(PollError::TooMany);
            }
            let known = store::participants(c, poll.id)?;
            if known.iter().any(|p| p.email.as_deref() == Some(email.as_str()) || (user.is_some() && p.user_hash == user.as_ref().map(|u| u.0.clone()))) {
                return Err(PollError::Invalid("duplicate"));
            }
            let pid = store::insert_participant(
                c,
                &store::NewParticipant {
                    poll_id: poll.id,
                    name: &name,
                    email: Some(&email),
                    invited: true,
                    required: input.required,
                    token_hash: Some(&bk::token_hash(&token)),
                    user: user.as_ref().map(|(h, l)| (h.as_str(), l.as_str())),
                },
                now(),
            )?;
            let organizer = organizer_name(c, &poll, &login);
            let (subject, text) = invitation_text(&poll, &organizer, &name, &links.personal(pid, &token), false, &tx);
            let mail = mail::plain(c, poll.calendar_id, &login, &email, &subject, &text)?;
            Ok((pid, mail))
        })
    })
    .await?;
    mail::kick(services, &Sending { session: session.clone(), now: true }, &[mail_id]).await;
    let v = owner_view(services, session, id).await?;
    v.participants.into_iter().find(|p| p.id == pid).ok_or(PollError::NotFound)
}

/// Send an invited participant their link again: a new one (only the
/// token's hash is kept, so a mail can only carry a new token; the old
/// link stops).
pub async fn resend(services: &Services, session: &SessionState, id: i64, pid: i64) -> R<()> {
    let reached = own(services, session, id).await?;
    if !reached.poll.voting(now()) {
        return Err(PollError::Closed);
    }
    let links = Links::new(services, &reached.poll.slug);
    let (login, poll) = (session.email.clone(), reached.poll.clone());
    let owner_lang = mail_text::owner_lang(services, &session.user_hash).await;
    let mail_id = owner_db(services, &session.user_hash, move |c| {
        db::write_atomic(c, |c| {
            let p = store::participant(c, poll.id, pid)?.ok_or(PollError::NotFound)?;
            let Some(email) = p.email.clone().filter(|_| p.invited) else { return Err(PollError::Invalid("participant")) };
            let token = bk::token(32);
            store::set_token(c, p.id, &bk::token_hash(&token))?;
            let organizer = organizer_name(c, &poll, &login);
            let tx = Texts::kept_or(p.language.as_deref(), owner_lang);
            let (subject, text) = invitation_text(&poll, &organizer, &p.name, &links.personal(p.id, &token), false, &tx);
            Ok(mail::plain(c, poll.calendar_id, &login, &email, &subject, &text)?)
        })
    })
    .await?;
    mail::kick(services, &Sending { session: session.clone(), now: true }, &[mail_id]).await;
    Ok(())
}

/// Whether a participant counts for picking the time by itself.
pub async fn set_required(services: &Services, session: &SessionState, id: i64, pid: i64, required: bool) -> R<OwnerParticipant> {
    let reached = own(services, session, id).await?;
    let done = owner_db(services, &session.user_hash, move |c| Ok(store::set_required(c, id, pid, required)?)).await?;
    if !done {
        return Err(PollError::NotFound);
    }
    auto_pick(services, &reached, false).await;
    let v = owner_view(services, session, id).await?;
    v.participants.into_iter().find(|p| p.id == pid).ok_or(PollError::NotFound)
}

/// Remove a participant, with their answers, comments and holds.
pub async fn remove_participant(services: &Services, session: &SessionState, id: i64, pid: i64) -> R<()> {
    let reached = own(services, session, id).await?;
    let p = owner_db(services, &session.user_hash, move |c| Ok(store::participant(c, id, pid)?)).await?.ok_or(PollError::NotFound)?;
    owner_db(services, &session.user_hash, move |c| Ok(store::delete_participant(c, id, pid)?)).await?;
    if let (Some(user), true) = (p.user_hash.as_deref(), p.hold) {
        sync_holds(services, user, &reached.poll, &[]).await;
    }
    auto_pick(services, &reached, false).await;
    Ok(())
}

/// Voting ends; the organiser picks a time (or reopens).
pub async fn close(services: &Services, session: &SessionState, id: i64) -> R<OwnerPoll> {
    let reached = own(services, session, id).await?;
    owner_db(services, &session.user_hash, move |c| {
        let poll = store::poll(c, id)?.ok_or(PollError::NotFound)?;
        if poll.status != "open" {
            return Err(PollError::Closed);
        }
        Ok(store::set_status(c, id, "closed", None, None, now())?)
    })
    .await?;
    refresh_due(services, &reached).await;
    owner_view(services, session, id).await
}

/// The organiser comments.
pub async fn owner_comment(services: &Services, session: &SessionState, id: i64, body: &str) -> R<OwnerPoll> {
    let body = checked_comment(body)?;
    owner_db(services, &session.user_hash, move |c| {
        store::poll(c, id)?.ok_or(PollError::NotFound)?;
        if store::count_comments(c, id)? >= super::MAX_COMMENTS {
            return Err(PollError::TooMany);
        }
        Ok(store::insert_comment(c, id, None, &body, now())?)
    })
    .await?;
    owner_view(services, session, id).await
}

/// The organiser removes a comment (theirs or a participant's).
pub async fn delete_comment(services: &Services, session: &SessionState, id: i64, comment: i64) -> R<()> {
    let gone = owner_db(services, &session.user_hash, move |c| Ok(store::delete_comment(c, id, comment)?)).await?;
    if gone { Ok(()) } else { Err(PollError::NotFound) }
}

fn checked_comment(body: &str) -> R<String> {
    let body = crate::booking::flow::clean(body, super::MAX_COMMENT + 1);
    if body.is_empty() || body.chars().count() > super::MAX_COMMENT {
        return Err(PollError::Invalid("comment"));
    }
    Ok(body)
}

// ---------------------------------------------------------------------------
// Picking the time, reopening
// ---------------------------------------------------------------------------

/// Who picked the time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickedBy {
    Organizer,
    /// The poll picked it by itself ([`super::auto_choice`]).
    Itself,
}

/// Pick `option`: the event in the poll's calendar with every participant's
/// address as a guest (the organiser's own apart), invited by iTIP; the
/// holds go. A poll picked by itself tells its organiser by mail.
pub async fn decide(services: &Services, reached: &Reached, option: i64, sending: &Sending, by: PickedBy) -> R<()> {
    let holders = holders(services, reached).await;
    let (poll_id, login) = (reached.poll.id, reached.owner_login.clone());
    let page = Links::new(services, &reached.poll.slug).page();
    let page_in = page.clone();
    let owner_lang = mail_text::owner_lang(services, &reached.owner_hash).await;
    let (event, calendar, guests, langs, poll, opt, mails) = owner_db(services, &reached.owner_hash, move |c| {
        db::write_atomic(c, |c| {
            let poll = store::poll(c, poll_id)?.ok_or(PollError::NotFound)?;
            if poll.status == "decided" {
                return Err(PollError::Closed);
            }
            let opt = store::options(c, poll.id)?.into_iter().find(|o| o.id == option).ok_or(PollError::Invalid("option"))?;
            let sender = crate::calendar::scheduling::deliver::organizer_for(c, poll.calendar_id, &login).map_err(|e| PollError::Db(format!("{e:?}")))?;
            let me = [sender.email.to_lowercase(), login.to_lowercase()];
            let mut guests: Vec<String> = Vec::new();
            for p in store::participants(c, poll.id)? {
                if let Some(e) = p.email.map(|e| e.to_lowercase())
                    && !me.contains(&e)
                    && !guests.contains(&e)
                {
                    guests.push(e);
                }
            }
            let (start_time, end_time, time_zone) = crate::booking::flow::event_times_on(&poll.time_zone, at(opt.start_at), at(opt.end_at));
            let mut description = poll.description.clone();
            if !description.is_empty() {
                description.push_str("\n\n");
            }
            description.push_str(&format!("Time picked in the meeting poll \"{}\": {page_in}", poll.title));
            let ev = db::calendar::CreateEvent {
                title: poll.title.clone(),
                description,
                location: poll.location.clone(),
                start_time,
                end_time,
                all_day: false,
                recurrence_rule: None,
                attendees: serde_json::to_string(&guests).unwrap_or_else(|_| "[]".into()),
                organizer: sender.email.clone(),
                status: "confirmed".to_string(),
                source: store::HOLD_SOURCE.to_string(),
                source_uid: None,
                source_message_uid: None,
                source_message_folder: None,
                meeting_url: None,
                color: None,
                reminder_minutes: None,
                time_zone: Some(time_zone),
            };
            let made = db::calendar::create_event_in(c, &ev, Some(poll.calendar_id))?;
            db::calendar::mark_created(c, &made.id, &login)?;
            store::set_status(c, poll.id, "decided", Some(opt.id), Some(&made.id), now())?;
            let mut mails = Vec::new();
            if by == PickedBy::Itself {
                let tx = Texts::new(owner_lang);
                let when = tx.when(at(opt.start_at), at(opt.end_at), zone_of(&poll));
                let text = format!("{}\r\n\r\n{}\r\n\r\n{page_in}\r\n", tx.hello(None), tx.get("poll.pickedItself", &[("title", &poll.title), ("when", &when)]));
                mails.push(mail::plain(c, poll.calendar_id, &login, &login, &tx.titled("poll.subject.pickedItself", &poll.title), &text)?);
            }
            let langs = languages_of(c, poll.id)?;
            Ok((made.id, poll.calendar_id, guests, langs, poll, opt, mails))
        })
    })
    .await?;
    mail::kick(services, sending, &mails).await;
    for (user, _) in holders {
        sync_holds(services, &user, &poll, &[]).await;
    }
    if !guests.is_empty() {
        let (ev, login) = (event.clone(), reached.owner_login.clone());
        match owner_db(services, &reached.owner_hash, move |c| Ok(mail::object_of(c, &ev, &login, None)?)).await {
            Ok(Some((obj, me, calendar))) => {
                if let Some(msg) = mail::request_now(&obj, &me) {
                    let w = wording_by_language(&langs, owner_lang, |tx| {
                        let when = tx.when(at(opt.start_at), at(opt.end_at), zone_of(&poll));
                        let text = format!(
                            "{}\r\n\r\n{}\r\n\r\n{}\r\n",
                            tx.hello(None),
                            tx.get("poll.picked", &[("title", &poll.title), ("when", &when)]),
                            tx.get("poll.thePoll", &[("link", &page)])
                        );
                        Words { subject: tx.titled("poll.subject.picked", &poll.title), text, html: None }
                    });
                    let out = mail::send_itip(services, sending, calendar, vec![msg.clone()], Some(msg), &event, w).await;
                    if out.status != "queued" && out.status != "held" {
                        tracing::warn!(status = out.status, code = ?out.code, "Poll: the invitations were not sent");
                    }
                }
            }
            _ => tracing::warn!("Poll: the picked time's event could not be read"),
        }
    }
    crate::calendar::notify(services, &reached.owner_hash, Some(calendar), None).await;
    refresh_due(services, reached).await;
    Ok(())
}

/// The organiser picks `option`.
pub async fn pick(services: &Services, session: &SessionState, id: i64, option: i64) -> R<OwnerPoll> {
    let reached = own(services, session, id).await?;
    decide(services, &reached, option, &Sending { session: session.clone(), now: true }, PickedBy::Organizer).await?;
    owner_view(services, session, id).await
}

/// Open voting again, with every answer kept: the picked time's event goes
/// (its guests get the cancellation), a deadline already past is dropped,
/// and the holds come back.
pub async fn reopen(services: &Services, session: &SessionState, id: i64) -> R<OwnerPoll> {
    let reached = own(services, session, id).await?;
    let login = session.email.clone();
    let owner_lang = mail_text::owner_lang(services, &session.user_hash).await;
    let before = owner_db(services, &session.user_hash, move |c| {
        db::write_atomic(c, |c| {
            let poll = store::poll(c, id)?.ok_or(PollError::NotFound)?;
            if poll.status == "open" {
                return Err(PollError::Invalid("status"));
            }
            let mut before = None;
            if let Some(ev) = poll.event_id.as_deref().filter(|e| crate::booking::store::event_exists(c, e).unwrap_or(false)) {
                before = mail::object_of(c, ev, &login, None)?.map(|o| (o, ev.to_string()));
                db::calendar::delete_event(c, ev)?;
            }
            let now = now();
            c.execute(
                "UPDATE polls SET status = 'open', chosen_option = NULL, event_id = NULL, reminded_at = NULL,
                     deadline = CASE WHEN deadline <= ?2 THEN NULL ELSE deadline END, updated_at = ?2 WHERE id = ?1",
                rusqlite::params![id, now],
            )
            .map_err(db::DbError::from)?;
            Ok((before, languages_of(c, id)?))
        })
    })
    .await?;
    let (before, langs) = before;
    if let Some(((obj, me, calendar), event)) = before {
        let messages = mail::planned(Some(&obj), None, &me);
        if !messages.is_empty() {
            let page = Links::new(services, &reached.poll.slug).page();
            let title = &reached.poll.title;
            let w = wording_by_language(&langs, owner_lang, |tx| Words {
                subject: tx.titled("poll.subject.cancelled", title),
                text: format!("{}\r\n\r\n{}\r\n\r\n{page}\r\n", tx.hello(None), tx.titled("poll.cancelled", title)),
                html: None,
            });
            mail::send_itip(services, &Sending { session: session.clone(), now: true }, calendar, messages, None, &event, w).await;
        }
        crate::calendar::notify(services, &session.user_hash, Some(calendar), None).await;
    }
    let reached = Reached { poll: own(services, session, id).await?.poll, ..reached };
    resync_holds(services, &reached).await;
    refresh_due(services, &reached).await;
    owner_view(services, session, id).await
}

/// Pick the time when the poll picks it by itself and an option qualifies
/// ([`super::auto_choice`]); whether it did. Errors are logged: this runs
/// after someone's answer, which stands either way.
pub async fn auto_pick(services: &Services, reached: &Reached, deadline_passed: bool) -> bool {
    if !reached.poll.auto_pick {
        return false;
    }
    let id = reached.poll.id;
    let choice = owner_db(services, &reached.owner_hash, move |c| {
        let Some(poll) = store::poll(c, id)? else { return Ok(None) };
        if poll.status == "decided" || !poll.auto_pick {
            return Ok(None);
        }
        let options: Vec<(i64, i64)> = store::options(c, id)?.iter().map(|o| (o.id, o.start_at)).collect();
        let answers = store::answers(c, id)?;
        let voters: Vec<Voter> = store::participants(c, id)?
            .into_iter()
            .map(|p| Voter { required: p.required, answered: p.answered_at.is_some(), answers: answers.get(&p.id).cloned().unwrap_or_default() })
            .collect();
        Ok(super::auto_choice(&options, &voters, now(), deadline_passed))
    })
    .await;
    match choice {
        Ok(Some(option)) => {
            let sending = mail::sending_for(services, &reached.owner_hash, &reached.owner_login);
            match decide(services, reached, option, &sending, PickedBy::Itself).await {
                Ok(()) => true,
                Err(PollError::Closed) => false,
                Err(e) => {
                    tracing::warn!(error = ?e, "Poll: picking the time by itself failed");
                    false
                }
            }
        }
        Ok(None) => false,
        Err(e) => {
            tracing::warn!(error = ?e, "Poll: checking whether to pick the time failed");
            false
        }
    }
}

// ---------------------------------------------------------------------------
// Answering, confirming an address, commenting
// ---------------------------------------------------------------------------

/// One answer as the page sends it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnswerInput {
    pub option: i64,
    pub answer: String,
}

/// A participant's answers.
#[derive(Debug, Clone)]
pub struct Vote {
    pub name: String,
    pub email: String,
    pub answers: Vec<AnswerInput>,
    /// A signed-in user holds their Yes times as tentative (`None`: as before).
    pub hold: Option<bool>,
    /// The page's interface language (their mails are in it, when Rave
    /// has it: `mail_text::given`; `None`: as before).
    pub language: Option<String>,
    /// Who sent it, for the per-client limits.
    pub client: String,
}

/// What became of an answer: the caller's reference when they are new
/// with the link (their browser keeps it), and the poll as they see it now.
#[derive(Debug, Clone, Serialize)]
pub struct Voted {
    #[serde(rename = "ref")]
    pub reference: Option<String>,
    pub poll: PollView,
}

fn parsed_answers(input: &[AnswerInput]) -> R<Vec<(i64, Answer)>> {
    if input.len() > super::MAX_OPTIONS {
        return Err(PollError::Invalid("answers"));
    }
    let mut out: Vec<(i64, Answer)> = Vec::new();
    for a in input {
        let answer = Answer::parse(&a.answer).ok_or(PollError::Invalid("answers"))?;
        out.retain(|(o, _)| *o != a.option);
        out.push((a.option, answer));
    }
    Ok(out)
}

/// Answer (or change one's answers). Someone new with the link gives a
/// name (and may give an address, confirmed by a mailed link before the
/// invitation goes there) and gets their reference back; a signed-in user
/// answers as themselves.
pub async fn vote(services: &Services, reached: &Reached, who: &Who, v: Vote) -> R<Voted> {
    if !reached.poll.voting(now()) {
        return Err(PollError::Closed);
    }
    let answers = parsed_answers(&v.answers)?;
    let name = one_line(&v.name, 100);
    let email = v.email.trim().to_lowercase();
    if !email.is_empty() && !crate::calendar::scheduling::plain_address(&email) {
        return Err(PollError::Invalid("email"));
    }
    let email_given = !email.is_empty();
    let public = public_on(services);
    let anonymous_new = matches!(who, Who::Link(None));
    let mut held = Vec::new();
    if anonymous_new {
        if reached.poll.audience != Audience::Link {
            return Err(PollError::NotInvited);
        }
        if !public {
            return Err(PollError::PublicOff);
        }
        if name.is_empty() {
            return Err(PollError::Invalid("name"));
        }
        let hour = std::time::Duration::from_secs(3600);
        held.push(limits::hold(&format!("poll-new\n{}\n{}", reached.poll.slug, v.client), super::CLIENT_NEW_PER_HOUR, hour).ok_or(PollError::Busy)?);
    }
    // An address typed with the link: a confirmation mail, within the
    // client's hourly budget of such mails (booking pages' too).
    let user_row = matches!(who, Who::User { .. });
    if email_given && !user_row {
        match limits::hold(&format!("mails\n{}", v.client), limits::CLIENT_CONFIRMATION_MAILS_PER_HOUR, std::time::Duration::from_secs(3600)) {
            Some(m) => held.push(m),
            None => {
                held.into_iter().for_each(limits::release);
                return Err(PollError::Busy);
            }
        }
    }
    let verify_token = bk::token(32);
    let edit_token = bk::token(32);
    let links = Links::new(services, &reached.poll.slug);
    let language = mail_text::given(v.language.as_deref());
    let owner_lang = mail_text::owner_lang(services, &reached.owner_hash).await;
    let (poll, who_c, login) = (reached.poll.clone(), who.clone(), reached.owner_login.clone());
    let (vt, et) = (verify_token.clone(), edit_token.clone());
    let written = owner_db(services, &reached.owner_hash, move |conn| {
        db::write_atomic(conn, |c| {
            let now = now();
            let poll = store::poll(c, poll.id)?.ok_or(PollError::NotFound)?;
            if !poll.voting(now) {
                return Err(PollError::Closed);
            }
            let options = store::options(c, poll.id)?;
            if answers.iter().any(|(o, _)| !options.iter().any(|x| x.id == *o)) {
                return Err(PollError::Invalid("answers"));
            }
            let mut fresh = None;
            let p = match find(c, &poll, &who_c)? {
                Some(p) => p,
                None => {
                    if store::count_participants(c, poll.id)? >= super::MAX_PARTICIPANTS {
                        return Err(PollError::TooMany);
                    }
                    let id = match &who_c {
                        Who::User { hash, login: user_login, name: user_name } => {
                            if poll.audience != Audience::Link {
                                return Err(PollError::NotInvited);
                            }
                            let shown = if name.is_empty() { user_name.clone() } else { name.clone() };
                            let user = Some((hash.as_str(), user_login.as_str()));
                            store::insert_participant(c, &store::NewParticipant { poll_id: poll.id, name: &shown, email: Some(user_login), invited: false, required: false, token_hash: None, user }, now)?
                        }
                        Who::Link(_) => {
                            if store::joined_since(c, poll.id, now - 3600)? >= super::MAX_NEW_PER_HOUR {
                                return Err(PollError::Busy);
                            }
                            fresh = Some(et.clone());
                            let hash = bk::token_hash(&et);
                            store::insert_participant(c, &store::NewParticipant { poll_id: poll.id, name: &name, email: None, invited: false, required: false, token_hash: Some(&hash), user: None }, now)?
                        }
                    };
                    store::participant(c, poll.id, id)?.ok_or_else(|| PollError::Db("participant not found after insert".into()))?
                }
            };
            store::set_answers(c, p.id, &answers, now)?;
            if !name.is_empty() && name != p.name {
                store::set_name(c, p.id, &name)?;
            }
            if let Some(l) = language.filter(|l| p.language.as_deref() != Some(*l)) {
                store::set_language(c, p.id, l)?;
            }
            let hold = match (p.user_hash.is_some(), v.hold) {
                (true, Some(h)) => {
                    store::set_hold(c, p.id, h)?;
                    h
                }
                (true, None) => p.hold,
                (false, _) => false,
            };
            let mut mails = Vec::new();
            // Someone with the link gives (or changes) the address the
            // invitation is to go to: it counts once confirmed. The mail
            // carries none of their words.
            if !email.is_empty() && p.user_hash.is_none() && !p.invited && p.email.as_deref() != Some(email.as_str()) && p.email_pending.as_deref() != Some(email.as_str()) {
                // Counted by the mails sent, not only by the addresses
                // waiting: a participant waits with one address at a time,
                // so one who kept changing it would mail without end.
                let waiting = store::pending_addresses(c, poll.id)?;
                let mailbox = bk::address_key(&email).0;
                let (sent, sent_to_mailbox) = store::confirmation_mails(c, poll.id, &mailbox, now)?;
                if waiting.len().max(sent) >= super::MAX_UNCONFIRMED
                    || waiting.iter().filter(|w| bk::address_key(w).0 == mailbox).count().max(sent_to_mailbox) >= super::MAX_UNCONFIRMED_PER_EMAIL
                {
                    return Err(PollError::Busy);
                }
                store::set_pending_email(c, p.id, &email, &bk::token_hash(&vt))?;
                store::add_confirmation_mail(c, poll.id, p.id, &mailbox, now)?;
                let tx = Texts::kept_or(language.or(p.language.as_deref()), owner_lang);
                let text = format!(
                    "{}\r\n\r\n{}\r\n\r\n{}\r\n\r\n{}\r\n",
                    tx.hello(None),
                    tx.titled("poll.confirm", &poll.title),
                    links.confirm(p.id, &vt),
                    tx.raw("poll.notYou")
                );
                mails.push(mail::plain(c, poll.calendar_id, &login, &email, &tx.titled("poll.subject.confirm", &poll.title), &text)?);
            }
            let yes_options: Vec<PollOption> = options.into_iter().filter(|o| o.start_at > now && answers.iter().any(|(id, a)| *id == o.id && *a == Answer::Yes)).collect();
            Ok((p.id, fresh, mails, p.user_hash.clone().filter(|_| hold).map(|_| yes_options), p.user_hash.clone()))
        })
    })
    .await;
    let (pid, fresh, mails, holds, user) = match written {
        Ok(w) => w,
        Err(e) => {
            held.into_iter().for_each(limits::release);
            return Err(e);
        }
    };
    if mails.is_empty() && email_given && !user_row {
        // No mail went: its place in the budget comes back.
        if let Some(m) = held.pop() {
            limits::release(m);
        }
    }
    let sending = mail::sending_for(services, &reached.owner_hash, &reached.owner_login);
    mail::kick(services, &sending, &mails).await;
    if let Some(user) = user {
        sync_holds(services, &user, &reached.poll, &holds.unwrap_or_default()).await;
    }
    auto_pick(services, reached, false).await;
    let who = match who {
        Who::Link(None) => Who::Link(Some((pid, edit_token.clone()))),
        w => w.clone(),
    };
    let reached = resolve_again(services, reached).await?;
    let poll = view(services, &reached, &who).await?;
    Ok(Voted { reference: fresh.map(|t| format!("{pid}.{t}")), poll })
}

async fn resolve_again(services: &Services, reached: &Reached) -> R<Reached> {
    let id = reached.poll.id;
    let poll = owner_db(services, &reached.owner_hash, move |c| Ok(store::poll(c, id)?)).await?.ok_or(PollError::NotFound)?;
    Ok(Reached { poll, ..reached.clone() })
}

/// The confirmation link of an address typed with the link was opened: the
/// invitation of the picked time goes there.
pub async fn verify(services: &Services, reached: &Reached, pid: i64, token: &str) -> R<()> {
    let (poll, token) = (reached.poll.id, token.to_string());
    owner_db(services, &reached.owner_hash, move |c| {
        let p = store::participant(c, poll, pid)?.ok_or(PollError::BadToken)?;
        if !p.verify_hash.as_deref().is_some_and(|h| bk::token_matches(&token, h)) {
            return Err(PollError::BadToken);
        }
        if let Some(address) = &p.email_pending {
            store::confirmed_mails(c, p.id, &bk::address_key(address).0)?;
        }
        Ok(store::confirm_email(c, p.id)?)
    })
    .await
}

/// A participant comments (only someone who takes part: answered, or invited).
pub async fn comment(services: &Services, reached: &Reached, who: &Who, body: &str) -> R<PollView> {
    let body = checked_comment(body)?;
    let (poll, who_c) = (reached.poll.clone(), who.clone());
    owner_db(services, &reached.owner_hash, move |c| {
        let p = find(c, &poll, &who_c)?.ok_or(PollError::NotInvited)?;
        if store::count_comments(c, poll.id)? >= super::MAX_COMMENTS {
            return Err(PollError::TooMany);
        }
        Ok(store::insert_comment(c, poll.id, Some(p.id), &body, now())?)
    })
    .await?;
    view(services, reached, who).await
}

// ---------------------------------------------------------------------------
// Holds: a user's Yes times as tentative events in their own calendar
// ---------------------------------------------------------------------------

/// The users who hold times of the poll: (data directory, participant).
async fn holders(services: &Services, reached: &Reached) -> Vec<(String, i64)> {
    let id = reached.poll.id;
    owner_db(services, &reached.owner_hash, move |c| Ok(store::participants(c, id)?.into_iter().filter(|p| p.hold).filter_map(|p| p.user_hash.map(|h| (h, p.id))).collect()))
        .await
        .unwrap_or_default()
}

/// Every holder's holds as their answers are now (after the times changed,
/// or the poll was reopened); none once a time is picked.
async fn resync_holds(services: &Services, reached: &Reached) {
    let id = reached.poll.id;
    let wanted = owner_db(services, &reached.owner_hash, move |c| {
        let Some(poll) = store::poll(c, id)? else { return Ok(Vec::new()) };
        let now = now();
        let options = store::options(c, id)?;
        let answers = store::answers(c, id)?;
        let mut out = Vec::new();
        for p in store::participants(c, id)? {
            let Some(user) = p.user_hash.filter(|_| p.hold) else { continue };
            let mine = answers.get(&p.id);
            let yes: Vec<PollOption> = if poll.status == "decided" {
                Vec::new()
            } else {
                options.iter().filter(|o| o.start_at > now && mine.and_then(|m| m.get(&o.id)) == Some(&Answer::Yes)).copied().collect()
            };
            out.push((user, yes));
        }
        Ok(out)
    })
    .await
    .unwrap_or_default();
    for (user, yes) in wanted {
        sync_holds(services, &user, &reached.poll, &yes).await;
    }
}

/// The user's holds of `poll` become `wanted`: tentative events in their
/// default calendar, one per option, those no longer wanted deleted. Only
/// the holds' own events (source `poll`, uid of this poll) are touched.
pub async fn sync_holds(services: &Services, user_hash: &str, poll: &Poll, wanted: &[PollOption]) {
    if !crate::calendar::sharing::owner_usable(&crate::calendar::sharing::Env::of(services), user_hash).await {
        return;
    }
    let (poll, wanted) = (poll.clone(), wanted.to_vec());
    let done = db::pool::with_user_db(&services.db_pool_manager, user_hash, move |c| {
        db::write_atomic(c, |c| {
            let have = store::holds(c, &poll.slug)?;
            let mut changed = false;
            for (event, option) in &have {
                if !wanted.iter().any(|o| o.id == *option) {
                    db::calendar::delete_event(c, event)?;
                    changed = true;
                }
            }
            let Ok(calendar) = db::calendars::resolve(c, None) else { return Ok::<_, db::DbError>((changed, None)) };
            for o in wanted.iter().filter(|o| !have.iter().any(|(_, id)| *id == o.id)) {
                let (start_time, end_time, time_zone) = crate::booking::flow::event_times_on(&poll.time_zone, at(o.start_at), at(o.end_at));
                let ev = db::calendar::CreateEvent {
                    title: poll.title.clone(),
                    description: "Held for a meeting poll until its time is picked.".to_string(),
                    location: poll.location.clone(),
                    start_time,
                    end_time,
                    all_day: false,
                    recurrence_rule: None,
                    attendees: "[]".to_string(),
                    organizer: String::new(),
                    status: "tentative".to_string(),
                    source: store::HOLD_SOURCE.to_string(),
                    source_uid: Some(format!("{}{}", store::hold_prefix(&poll.slug), o.id)),
                    source_message_uid: None,
                    source_message_folder: None,
                    meeting_url: None,
                    color: None,
                    reminder_minutes: None,
                    time_zone: Some(time_zone),
                };
                db::calendar::create_event_in(c, &ev, Some(calendar))?;
                changed = true;
            }
            Ok((changed, Some(calendar)))
        })
    })
    .await;
    match done {
        Ok((true, calendar)) => crate::calendar::notify(services, user_hash, calendar, None).await,
        Ok(_) => {}
        Err(e) => tracing::warn!(error = %e, "Poll: holding a voter's times failed"),
    }
}

/// The organiser is deleted (`users::shutdown::delete_user_data`, with
/// [`store::user_holders`] read before): each holder's holds of the poll go
/// from their calendar, as deleting the poll removes them, since nothing
/// would remove them later. No Services there, so no live refresh: their
/// calendar shows it at its next load.
pub async fn forget_holds(pool: &db::pool::DbPoolManager, holders: Vec<(String, String)>) {
    for (slug, user) in holders {
        let gone = db::pool::with_user_db(pool, &user, move |c| {
            db::write_atomic(c, |c| {
                for (event, _) in store::holds(c, &slug)? {
                    db::calendar::delete_event(c, &event)?;
                }
                Ok::<_, db::DbError>(())
            })
        })
        .await;
        if let Err(e) = gone {
            tracing::warn!(error = %e, "Poll: removing a deleted organiser's holds failed");
        }
    }
}

// ---------------------------------------------------------------------------
// The sweep: reminders, the deadline, removal
// ---------------------------------------------------------------------------

/// Look at a poll the sweep found due: remind, close at the deadline (and
/// pick the time by itself), remove it [`super::KEEP_DAYS`] after its last
/// time; then note when to look again.
pub async fn tick(services: &Services, slug: &str, owner_hash: &str, owner_login: &str) {
    let later = |services: &Services| {
        // The organiser's database cannot be read now (their account is
        // disabled, or being removed): look again tomorrow.
        let (s, o, due) = (slug.to_string(), owner_hash.to_string(), now() + 86_400);
        let services = services.clone();
        async move {
            let _ = server(&services, move |c| store::set_due(c, &s, &o, due)).await;
        }
    };
    if !crate::calendar::sharing::owner_usable(&crate::calendar::sharing::Env::of(services), owner_hash).await {
        return later(services).await;
    }
    let s = slug.to_string();
    let poll = match owner_db(services, owner_hash, move |c| Ok(store::poll_by_slug(c, &s)?)).await {
        Ok(Some(poll)) => poll,
        Ok(None) => {
            let (s, o) = (slug.to_string(), owner_hash.to_string());
            let _ = server(services, move |c| store::remove_link(c, &s, &o)).await;
            return;
        }
        Err(e) => {
            tracing::warn!(error = ?e, "Poll sweep: reading a poll failed");
            return later(services).await;
        }
    };
    let reached = Reached { owner_hash: owner_hash.to_string(), owner_login: owner_login.to_string(), poll };
    let now_t = now();
    let id = reached.poll.id;
    let last_end = owner_db(services, owner_hash, move |c| Ok(store::options(c, id)?.iter().map(|o| o.end_at).max())).await.ok().flatten();
    if now_t >= last_end.unwrap_or(reached.poll.created_at).max(reached.poll.created_at) + super::KEEP_DAYS * 86_400 {
        let holders = holders(services, &reached).await;
        let _ = owner_db(services, owner_hash, move |c| Ok(store::delete_poll(c, id)?)).await;
        let (s, o) = (slug.to_string(), owner_hash.to_string());
        let _ = server(services, move |c| store::remove_link(c, &s, &o)).await;
        for (user, _) in holders {
            sync_holds(services, &user, &reached.poll, &[]).await;
        }
        return;
    }
    if reached.poll.status == "open"
        && let Some(deadline) = reached.poll.deadline
    {
        if now_t >= deadline {
            let _ = owner_db(services, owner_hash, move |c| Ok(store::set_status(c, id, "closed", None, None, now())?)).await;
            let reached = Reached { poll: Poll { status: "closed".into(), ..reached.poll.clone() }, ..reached.clone() };
            if !auto_pick(services, &reached, true).await {
                tell_closed(services, &reached).await;
            }
        } else if reached.poll.reminded_at.is_none() && now_t >= deadline - super::REMIND_BEFORE {
            remind(services, &reached).await;
        }
    }
    refresh_due(services, &reached).await;
}

/// The poll closed at its deadline without a time: its organiser is told.
async fn tell_closed(services: &Services, reached: &Reached) {
    let (poll, login) = (reached.poll.clone(), reached.owner_login.clone());
    let links = Links::new(services, &poll.slug);
    let tx = Texts::new(mail_text::owner_lang(services, &reached.owner_hash).await);
    let mail = owner_db(services, &reached.owner_hash, move |c| {
        let text = format!("{}\r\n\r\n{}\r\n\r\n{}\r\n", tx.hello(None), tx.titled("poll.closed", &poll.title), links.page());
        Ok(mail::plain(c, poll.calendar_id, &login, &login, &tx.titled("poll.subject.closed", &poll.title), &text)?)
    })
    .await;
    match mail {
        Ok(id) => mail::kick(services, &mail::sending_for(services, &reached.owner_hash, &reached.owner_login), &[id]).await,
        Err(e) => tracing::warn!(error = ?e, "Poll: telling the organiser it closed failed"),
    }
}

/// A day before the deadline: invited participants who have not answered
/// get their link again (a new one, as [`resend`]), once.
async fn remind(services: &Services, reached: &Reached) {
    let (poll, login) = (reached.poll.clone(), reached.owner_login.clone());
    let links = Links::new(services, &poll.slug);
    let owner_lang = mail_text::owner_lang(services, &reached.owner_hash).await;
    let mails = owner_db(services, &reached.owner_hash, move |c| {
        db::write_atomic(c, |c| {
            let now = now();
            let organizer = organizer_name(c, &poll, &login);
            let mut mails = Vec::new();
            for p in store::participants(c, poll.id)? {
                let Some(email) = p.email.clone().filter(|_| p.invited && p.answered_at.is_none() && p.reminded_at.is_none()) else { continue };
                let token = bk::token(32);
                store::set_token(c, p.id, &bk::token_hash(&token))?;
                store::set_reminded_participant(c, p.id, now)?;
                let tx = Texts::kept_or(p.language.as_deref(), owner_lang);
                let (subject, text) = invitation_text(&poll, &organizer, &p.name, &links.personal(p.id, &token), true, &tx);
                mails.push(mail::plain(c, poll.calendar_id, &login, &email, &subject, &text)?);
            }
            store::set_reminded(c, poll.id, now)?;
            Ok(mails)
        })
    })
    .await;
    match mails {
        Ok(ids) => mail::kick(services, &mail::sending_for(services, &reached.owner_hash, &reached.owner_login), &ids).await,
        Err(e) => tracing::warn!(error = ?e, "Poll: the reminders failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(options: Vec<(&str, &str)>) -> PollInput {
        PollInput {
            calendar_id: 1,
            title: "Planning".into(),
            description: String::new(),
            location: String::new(),
            time_zone: None,
            audience: None,
            show_votes: true,
            deadline: None,
            auto_pick: false,
            options: options.into_iter().map(|(s, e)| OptionInput { start: s.into(), end: e.into() }).collect(),
        }
    }

    #[test]
    fn polls_are_checked() {
        let now = DateTime::parse_from_rfc3339("2027-03-01T00:00:00Z").unwrap().timestamp();
        let (f, times) = checked(input(vec![("2027-03-02T10:00:00Z", "2027-03-02T11:00:00Z"), ("2027-03-02T09:00:00Z", "2027-03-02T10:00:00Z"), ("2027-03-02T10:00:00Z", "2027-03-02T11:00:00Z")]), "Europe/Stockholm", now).unwrap();
        assert_eq!((f.audience, f.time_zone.as_str(), times.len()), (Audience::Link, "Europe/Stockholm", 2), "the same time once, in order");
        assert!(times[0].0 < times[1].0);
        assert_eq!(checked(input(vec![]), "UTC", now).unwrap_err(), PollError::Invalid("options"));
        assert_eq!(checked(input(vec![("2027-03-02T10:00:00Z", "2027-03-02T09:00:00Z")]), "UTC", now).unwrap_err(), PollError::Invalid("options"));
        assert_eq!(checked(input(vec![("2029-03-02T10:00:00Z", "2029-03-02T11:00:00Z")]), "UTC", now).unwrap_err(), PollError::Invalid("options"), "too far ahead");
        let mut i = input(vec![("2027-03-02T10:00:00Z", "2027-03-02T11:00:00Z")]);
        i.title = "a\u{7}b".into();
        assert_eq!(checked(i, "UTC", now).unwrap_err(), PollError::Invalid("title"));
        let mut i = input(vec![("2027-03-02T10:00:00Z", "2027-03-02T11:00:00Z")]);
        i.audience = Some("everyone".into());
        assert_eq!(checked(i, "UTC", now).unwrap_err(), PollError::Invalid("audience"));
        let mut i = input(vec![("2027-03-02T10:00:00Z", "2027-03-02T11:00:00Z")]);
        i.location = "Room\n1".into();
        assert_eq!(checked(i, "UTC", now).unwrap().0.location, "Room 1", "one line");
    }

    #[test]
    fn answers_parse_and_the_last_one_counts() {
        let a = parsed_answers(&[AnswerInput { option: 1, answer: "yes".into() }, AnswerInput { option: 1, answer: "no".into() }, AnswerInput { option: 2, answer: "maybe".into() }]).unwrap();
        assert_eq!(a, vec![(1, Answer::No), (2, Answer::Maybe)]);
        assert_eq!(parsed_answers(&[AnswerInput { option: 1, answer: "sure".into() }]).unwrap_err(), PollError::Invalid("answers"));
    }
}
