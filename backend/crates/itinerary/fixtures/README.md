# Sample mails for the rules

`rail-confirmation.txt`, `air-confirmation.txt`, `car-rental.txt`, `salon-booking.txt` and
`coach-ticket.txt` are made up, for the example rules in `../rules/examples/`;
`sj-confirmation.*` is made up in SJ's layout.

The other samples (each with a `.license` file beside it) are adapted from the test data of
[KDE Itinerary](https://invent.kde.org/pim/kitinerary), `autotests/extractordata/`, which that
project's `REUSE.toml` puts under CC0-1.0. Only those samples are used: KDE Itinerary's extractor
scripts (`src/lib/scripts/*.js`) are LGPL and nothing in Rave's rules comes from them; the rules
are written from the samples alone. Each sample keeps the sender's layout and texts, with every
person's name, address, phone number and email, the booking references, ticket numbers and
payment details replaced with made-up ones (Alice Example, ABC123, example.com). The `.license`
file names the sample it comes from.
