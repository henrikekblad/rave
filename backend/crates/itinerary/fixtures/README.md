# Sample mails for the rules

`rail-confirmation.txt`, `air-confirmation.txt`, `car-rental.txt`, `salon-booking.txt` and
`coach-ticket.txt` are made up, for the example rules in `../rules/examples/`;
`sj-confirmation.*` is made up in SJ's layout.

`bookingcom-*`, `norwegian-*` and `witbooking-*` are hand-written fixtures modelled on the layout of
real confirmations; no real data. Only the labels, headings and line layout the rules depend on are
kept, in the sender's language; every name, booking reference, address, place, date and price is
made up (Alice Example, ABC123, example.com).

The other samples (each with a `.license` file beside it) are adapted from the test data of
[KDE Itinerary](https://invent.kde.org/pim/kitinerary), `autotests/extractordata/`, which that
project's `REUSE.toml` puts under CC0-1.0. Only those samples are used: KDE Itinerary's extractor
scripts (`src/lib/scripts/*.js`) are LGPL and nothing in Rave's rules comes from them; the rules
are written from the samples alone. Each sample keeps the sender's layout and texts, with every
person's name, address, phone number and email, the booking references, ticket numbers and
payment details replaced with made-up ones (Alice Example, ABC123, example.com). The `.license`
file names the sample it comes from.

`uic/fcb-*.hex` are three of the UIC's own encoded FCB test tickets (made-up values), as hex,
from [UIC-barcode](https://github.com/UnionInternationalCheminsdeFer/UIC-barcode)'s tests
(Apache-2.0; the `.license` file beside each names its source): they check the FCB reader
against the UIC's encoder. The other FCB tests encode their own made-up tickets.
