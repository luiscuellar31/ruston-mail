//! The fictional mail the demo starts with: who wrote what, where it sits
//! and how long ago it came.

use super::*;

const DESIGN_REVIEW_THREAD: [&str; 3] = [
    "Hi Demo,\n\nI reviewed the settings screen. The account section reads clearly, but the notification toggles need stronger labels. I left comments on the latest mockup.\n\nCould you update those labels before tomorrow's review?\n\nThanks,\nAlex",
    "Hi Alex,\n\nI updated the notification labels and grouped the recovery options under Security. I also added helper text for the two settings that were ambiguous.\n\nThe revised mockup is ready for another pass.\n\nThanks,\nDemo",
    "Hi Demo,\n\nThe revised settings screen looks good. The new labels remove the ambiguity, and the Security grouping feels natural.\n\nI marked the review complete. No further changes from me.\n\nThanks,\nAlex",
];

const OFFSITE_THREAD: [&str; 7] = [
    "Hi everyone,\n\nPlease add your topics for the offsite by Friday. I have reserved the morning for planning and the afternoon for team discussions.\n\nThanks,\nSam",
    "Hi Sam,\n\nPlease add a 30-minute onboarding retrospective. I would like to capture what helped recent hires and what we should change.\n\nThanks,\nDemo",
    "Hi all,\n\nI would like 45 minutes for customer interview themes. I can bring three recordings and a short summary of recurring feedback.\n\nPriya",
    "Hi Priya,\n\nI added the customer interview session after lunch. The agenda still has a 30-minute open slot before the closing discussion.\n\nThanks,\nDemo",
    "Hi everyone,\n\nCould we use the open slot for next quarter's technical risks? I can facilitate and send three prompts beforehand.\n\nJordan",
    "Hi Jordan,\n\nAdded. I also moved the break forward by 15 minutes so the afternoon sessions do not run together.\n\nThanks,\nDemo",
    "Hi all,\n\nThe agenda is now final. We will meet in Cedar Room at 09:00; breakfast and coffee arrive at 08:45.\n\nSee you Friday,\nSam",
];

const TRANSLATION_THREAD: [&str; 5] = [
    "Hi Demo,\n\nI attached the first proposal for the translation workflow. It covers string extraction, reviewer assignment, and the release cutoff.\n\nCould you check the engineering steps?\n\nThanks,\nRiley",
    "Hi Riley,\n\nThe flow looks workable. I added comments about plural forms and requested that screenshots include the string key.\n\nThanks,\nDemo",
    "Hi Demo,\n\nI reviewed the proposal too. Please add a step for documenting character limits before translators begin. That should prevent late layout fixes.\n\nAlex",
    "Hi Alex,\n\nGood point. I added character limits to the handoff checklist and clarified who approves exceptions.\n\nThanks,\nDemo",
    "Hi both,\n\nI incorporated the comments and marked the remaining decisions. The proposal is ready for Friday's workflow review.\n\nThanks,\nRiley",
];

const KEYBOARD_SHORTCUTS_THREAD: [&str; 4] = [
    "Hi Drew,\n\nI drafted shortcuts for archive, delete, reply, and folder navigation. I avoided single-letter shortcuts while the cursor is inside a text field.\n\nCould you review the key choices?\n\nThanks,\nDemo",
    "Hi Demo,\n\nThe list is a good start. I suggest using bracket keys for conversation navigation and keeping J/K available for the message list.\n\nDrew",
    "Hi Drew,\n\nI revised the proposal and added a conflict table for macOS, Windows, and Linux. J/K now moves through the list as suggested.\n\nThanks,\nDemo",
    "Hi Demo,\n\nThe revised shortcuts look consistent across platforms. I approved the proposal and opened one follow-up for screen-reader announcements.\n\nThanks,\nDrew",
];

const APARTMENT_VIEWING_THREAD: [&str; 6] = [
    "Hi Robin,\n\nI am interested in the apartment on Oak Avenue. Do you have any viewing times after 17:00 this week?\n\nThanks,\nDemo",
    "Hi Demo,\n\nI can show it Tuesday at 17:30 or Thursday at 18:15. The viewing takes about 30 minutes.\n\nBest,\nRobin",
    "Hi Robin,\n\nTuesday at 17:30 works for me. Is there bicycle parking in the building?\n\nThanks,\nDemo",
    "Hi Demo,\n\nYes, there is a locked bicycle room beside the rear entrance. Please bring a photo ID for the front desk.\n\nRobin",
    "Hi Robin,\n\nGreat, I will bring my ID. I expect to arrive a few minutes early.\n\nThanks,\nDemo",
    "Hi Demo,\n\nYou are confirmed for Tuesday at 17:30. Use the north entrance and ask the front desk for apartment 4B.\n\nBest,\nRobin",
];

const GARDEN_FENCE_THREAD: [&str; 2] = [
    "Hi Emerson,\n\nTwo boards on the shared garden fence came loose in last night's wind. Could you look at them this weekend and estimate the repair?\n\nThanks,\nDemo",
    "Hi Demo,\n\nI checked the fence this morning. The posts are sound, so we only need three new boards and exterior screws. I can repair it Saturday after 10:00.\n\nEmerson",
];

const MOVING_BOXES_THREAD: [&str; 3] = [
    "Hi Demo,\n\nI saved twelve medium moving boxes and a roll of packing paper for you. They are folded in my garage.\n\nJordan",
    "Hi Jordan,\n\nThat is perfect. Could I pick them up Wednesday around 18:30?\n\nThanks,\nDemo",
    "Hi Demo,\n\nWednesday at 18:30 works. I will leave the garage light on and bring the boxes to the driveway.\n\nJordan",
];

const CONFERENCE_TRAVEL_THREAD: [&str; 4] = [
    "Hi Taylor,\n\nI found two train options for the conference. The 08:10 service arrives before registration and costs less than the later express.\n\nWhich one do you prefer?\n\nThanks,\nDemo",
    "Hi Demo,\n\nPlease book the 08:10 train. I will travel with one carry-on bag and do not need a flexible ticket.\n\nTaylor",
    "Hi Taylor,\n\nBooked. Your outbound seat is 12A, and the return train leaves at 18:40 on Friday.\n\nThanks,\nDemo",
    "Hi Demo,\n\nI received the tickets and added both trips to my calendar. Thanks for arranging everything.\n\nTaylor",
];

pub(super) const LONG_BODY: &str = "\
Hi Demo,

This message is intentionally long so the reader can be checked with content that does not fit on one screen.

The first part describes the background. The team spent the last few weeks collecting feedback from people who tried the early builds. Most of the comments were about navigation, a few were about wording, and a handful were about how dates are shown in different places.

The second part lists what we agreed to change. Navigation between folders should feel instant. Long names and subjects should never push other content out of view. Dates in the list should stay short, while the reader can show the complete date and time.

The third part is about timing. Nothing here is urgent, and it is fine to pick this up after the current work is finished. If something is unclear, reply to this thread and we can talk it through.

Here is a deliberately long link without spaces, to check that it wraps instead of widening the panel: https://example.com/projects/demo/reader/a-very-long-path-segment-without-any-spaces-that-must-wrap-inside-the-reading-panel?section=layout&check=wrapping

Finally, a list of small follow-ups:
- keep the spacing consistent between messages
- make the collapsed header easy to recognize
- check the layout at a narrow window width
- confirm that scrolling reaches the end of this message

Thanks for reading all the way to the end.

Morgan";

pub(super) const GARDEN_VOLUNTEERS: &[&str] = &[
    "demo@example.com",
    "volunteers@example.org",
    "sam.chen@example.com",
    "priya.natarajan@example.com",
    "jordan.lee@example.com",
    "casey.kim@example.com",
    "harper.singh@example.com",
    "robin.fischer@example.com",
    "spring-planting-weekend-volunteer-coordination-list@example.org",
];

impl Fixture {
    fn unread(self) -> Self {
        Self {
            unread: true,
            ..self
        }
    }

    fn starred(self) -> Self {
        Self {
            starred: true,
            ..self
        }
    }

    /// Marks the bodies as HTML, so they reach the reader as a rich body.
    fn html(self) -> Self {
        Self { html: true, ..self }
    }

    fn thread(self, bodies: &[&'static str]) -> Self {
        Self {
            bodies: bodies.iter().map(|body| (*body).to_owned()).collect(),
            ..self
        }
    }

    fn to(self, to: &'static [&'static str]) -> Self {
        Self {
            to: to.iter().map(|address| (*address).to_owned()).collect(),
            ..self
        }
    }

    /// Gives it these labels of the demo account, by ID.
    fn labeled(self, labels: &[&str]) -> Self {
        Self {
            labels: labels.iter().map(|label| (*label).to_owned()).collect(),
            ..self
        }
    }

    /// Gives it a mailing list to leave, this way.
    fn leaves_list(self, unsubscribe: Unsubscribe) -> Self {
        Self {
            unsubscribe: Some(unsubscribe),
            ..self
        }
    }

    /// Files it in the folder the demo account made.
    fn in_receipts(self) -> Self {
        Self {
            folder: receipts(),
            ..self
        }
    }
}

fn mail(
    folder: MailFolder,
    correspondents: &'static str,
    subject: &'static str,
    age: i64,
    body: &'static str,
) -> Fixture {
    Fixture {
        folder: folder.into(),
        labels: Vec::new(),
        outgoing: matches!(folder, MailFolder::Sent | MailFolder::Drafts),
        correspondents: correspondents.to_owned(),
        subject: subject.to_owned(),
        age,
        unread: false,
        starred: false,
        bodies: vec![body.to_owned()],
        html: false,
        to: Vec::new(),
        composed: false,
        address: 0,
        deleted: false,
        unsubscribe: None,
    }
}

pub(super) fn fixtures() -> Vec<Fixture> {
    use MailFolder::{Archive, Drafts, Inbox, Sent, Spam};

    vec![
        mail(
            Inbox,
            "Alex Rivera",
            "Design review notes for the settings screen",
            12 * MINUTE,
            DESIGN_REVIEW_THREAD[0],
        )
        .unread()
        .thread(&DESIGN_REVIEW_THREAD)
        .labeled(&[WORK]),
        mail(
            Inbox,
            "noreply@example.org",
            "Your weekly storage summary",
            48 * MINUTE,
            "You are using 1.8 GB of your 5 GB mailbox storage. That is 36% of your current plan.\n\nArchive or delete large messages to free space. No action is required at this time.",
        )
        .unread(),
        mail(
            Inbox,
            "Sam Chen, Priya Natarajan, Jordan Lee",
            "Re: Offsite agenda, please add your topics by Friday",
            2 * HOUR,
            OFFSITE_THREAD[0],
        )
        .unread()
        .starred()
        .thread(&OFFSITE_THREAD)
        .labeled(&[WORK, TRAVEL]),
        mail(
            Inbox,
            "Taylor Brooks",
            "",
            5 * HOUR,
            "Hi Demo,\n\nYou left your blue notebook in the meeting room. I put it in the top drawer beside the printer so it does not get lost.\n\nTaylor",
        ),
        mail(
            Inbox,
            "Dr. Maximiliana Konstantinopoulou-Everhart, Office of Interdepartmental Coordination",
            "Room booking confirmed",
            9 * HOUR,
            "Hello Demo,\n\nCedar Room is confirmed for September 18 from 09:00 to 12:00. The room seats 18 people and includes a display, speakerphone, and whiteboard.\n\nPlease cancel by noon the previous day if your plans change.\n\nRegards,\nMaximiliana",
        ),
        mail(
            Inbox,
            "Morgan Patel",
            "A very long subject line that keeps going to check how the conversation list \
             truncates text that does not fit in a single row of the layout",
            DAY,
            LONG_BODY,
        )
        .unread(),
        mail(
            Inbox,
            "Community Garden Club",
            "Volunteer schedule for the spring planting weekend",
            2 * DAY,
            "Hello volunteers,\n\nThe spring planting weekend runs Saturday from 08:30 to 13:00. Meet beside the tool shed for assignments.\n\nTeams will prepare beds, spread compost, plant seedlings, and repair irrigation lines. Bring gloves, a water bottle, and clothes suitable for light rain.\n\nReply by Thursday if your availability changed.\n\nCommunity Garden Club",
        )
        .to(GARDEN_VOLUNTEERS)
        .leaves_list(Unsubscribe::Mail {
            to: vec!["leave@garden.example.org".to_owned()],
            subject: "unsubscribe volunteers".to_owned(),
            body: "Unsubscribe".to_owned(),
        }),
        mail(
            Inbox,
            "Casey Kim",
            "Lunch on Thursday?",
            2 * DAY + 3 * HOUR,
            "Hi Demo,\n\nAre you free for lunch Thursday at 12:30? The new noodle place near the station has outdoor tables.\n\nCasey",
        )
        .starred()
        .labeled(&[FAMILY]),
        mail(
            Inbox,
            "billing@example.com",
            "Invoice #1042 is available",
            3 * DAY,
            "Hello,\n\nInvoice #1042 for $48.00 is ready. Payment is due September 25.\n\nThis invoice covers your September workspace subscription. Sign in to your account to view the itemized invoice or update your payment method.",
        ),
        mail(
            Inbox,
            "Riley Park, Alex Rivera",
            "Re: Draft proposal for the translation workflow",
            4 * DAY,
            TRANSLATION_THREAD[0],
        )
        .thread(&TRANSLATION_THREAD),
        mail(
            Inbox,
            "Jamie Ortiz",
            "Photos from the hiking trip",
            6 * DAY,
            "Hi Demo,\n\nI uploaded the photos from Saturday's hike. The folder includes the ridge viewpoint, the old fire tower, and our very muddy finish.\n\nMy favorite is IMG_1842. Feel free to add yours to the same album.\n\nJamie",
        )
        .starred()
        .labeled(&[FAMILY]),
        mail(
            Inbox,
            "Build Bot",
            "Nightly build succeeded",
            7 * DAY,
            "Nightly build 1847 completed successfully.\n\nTarget: main\nCommit: 8f31c2a\nTests: 76 passed\nWarnings: 0\nDuration: 4m 12s\n\nArtifacts remain available for 14 days.",
        ),
        mail(
            Inbox,
            "Avery Quinn",
            "Question about the API rate limits",
            9 * DAY,
            "Hi Demo,\n\nI am integrating the reports endpoint and want to confirm the rate limit. Does the limit apply per API token or across the whole account?\n\nWe expect short bursts of about 20 requests when a dashboard opens, followed by one refresh every five minutes.\n\nThanks,\nAvery",
        )
        .unread(),
        mail(
            Inbox,
            "Library Notifications",
            "Your reserved book is ready for pickup",
            12 * DAY,
            "Your hold is ready for pickup.\n\nTitle: The Left Hand of Darkness\nPickup location: Central Library\nHold shelf: C-17\nCollect by: September 16\n\nBring your library card or photo ID. The hold will return to circulation after the collection date.",
        ),
        mail(
            Inbox,
            "Drew Nakamura",
            "Re: Keyboard shortcuts proposal",
            15 * DAY,
            KEYBOARD_SHORTCUTS_THREAD[0],
        )
        .thread(&KEYBOARD_SHORTCUTS_THREAD),
        mail(
            Inbox,
            "Neighborhood Newsletter",
            "Monthly updates and upcoming events",
            18 * DAY,
            "Hello neighbors,\n\nThis month, crews will resurface Pine Street from September 21 to 23. Street parking will be unavailable between 07:00 and 17:00.\n\nThe autumn swap meet is Saturday, September 26, in the community hall. Table reservations close next Monday.\n\nThe next neighborhood meeting is October 2 at 19:00.",
        )
        .leaves_list(Unsubscribe::OneClick),
        mail(
            Inbox,
            "Harper Singh",
            "The recipe you asked about",
            21 * DAY,
            "Hi Demo,\n\nHere is the lentil soup recipe. Cook one diced onion with cumin, add red lentils, tomatoes, and vegetable stock, then simmer for 25 minutes.\n\nFinish with lemon juice and chopped parsley. I usually add smoked paprika when the tomatoes are mild.\n\nHarper",
        ),
        mail(
            Inbox,
            "Sam Chen",
            "Slides from yesterday's talk",
            25 * DAY,
            "Hi Demo,\n\nI attached the slides from yesterday's accessibility talk. Slides 18 through 24 contain the keyboard testing checklist we discussed afterward.\n\nThe speaker also shared the contrast tool here: https://example.org/tools/contrast-checker\n\nSam",
        ),
        mail(
            Inbox,
            "Security Team",
            "New sign-in from a desktop app",
            30 * DAY,
            "A new sign-in to your account was detected.\n\nApplication: Ruston desktop\nPlatform: macOS\nApproximate location: Mexico City, Mexico\nTime: August 12 at 14:36\n\nIf this was you, no action is needed. If you do not recognize this sign-in, revoke the session and change your password.",
        )
        .unread(),
        mail(
            Inbox,
            "Robin Fischer",
            "Re: Apartment viewing times",
            34 * DAY,
            APARTMENT_VIEWING_THREAD[0],
        )
        .thread(&APARTMENT_VIEWING_THREAD),
        mail(
            Inbox,
            "Event Tickets",
            "Your ticket for the Friday concert",
            40 * DAY,
            "Your mobile ticket is ready.\n\nEvent: The Paper Satellites\nDate: Friday, August 7 at 20:00\nVenue: North Hall\nSection: Floor\nEntry: Door B\n\nOpen the ticket before arriving. Screenshots cannot refresh if the event code changes.",
        ),
        mail(
            Inbox,
            "Parker Diaz",
            "Book club: next month's pick",
            47 * DAY,
            "Hi everyone,\n\nNext month's book is Piranesi by Susanna Clarke. We will meet September 3 at 19:00 in the upstairs room at Page & Cup.\n\nI will send three discussion questions the week before.\n\nParker",
        ),
        mail(
            Inbox,
            "",
            "Automated message without a sender name",
            55 * DAY,
            "This automated message intentionally has no sender display name.\n\nReference: DEMO-2048\nStatus: Delivery complete\nRecorded at: 10:42 UTC\n\nNo reply is monitored for this address.",
        ),
        mail(
            Inbox,
            "Quinn Adler",
            "Old laptop for sale",
            63 * DAY,
            "Hi Demo,\n\nI am selling my 13-inch laptop from 2021. It has 16 GB of memory, a 512 GB drive, and a fresh battery replacement.\n\nI am asking $420 and can bring it to the office if you want to inspect it.\n\nQuinn",
        ),
        mail(
            Inbox,
            "Travel Desk",
            "Itinerary changes for your trip",
            72 * DAY,
            "Hello Demo,\n\nYour outbound flight now departs at 16:20, 55 minutes later than scheduled. The flight number and arrival terminal are unchanged.\n\nYour airport transfer has been moved to 13:15. The updated itinerary is attached.\n\nTravel Desk",
        )
        .starred()
        .labeled(&[TRAVEL]),
        mail(
            Inbox,
            "Emerson Cole",
            "Re: Garden fence repair",
            80 * DAY,
            GARDEN_FENCE_THREAD[0],
        )
        .thread(&GARDEN_FENCE_THREAD),
        mail(
            Inbox,
            "Language Exchange Group",
            "Meeting moved to the cafe on Elm Street",
            95 * DAY,
            "Hello everyone,\n\nTuesday's language exchange has moved to Elm Street Cafe because the library closes early. We will meet at 18:30 at the large table upstairs.\n\nThis week's themes are travel problems and asking for directions. New participants are welcome.",
        ),
        mail(
            Inbox,
            "Kai Morgan",
            "Thanks for the help!",
            110 * DAY,
            "Hi Demo,\n\nThanks for helping me recover the presentation before the client call. The exported copy opened correctly, and we finished with time to spare.\n\nI owe you coffee.\n\nKai",
        ),
        mail(
            Inbox,
            "Frankie Hale",
            "Podcast recommendations",
            130 * DAY,
            "Hi Demo,\n\nYou asked for podcasts for long walks. Try Articles of Interest for design stories, Cautionary Tales for history, and Twenty Thousand Hertz for sound.\n\nStart with the episodes about pockets, the cobra effect, and notification sounds.\n\nFrankie",
        ),
        mail(
            Inbox,
            "Support",
            "Your ticket has been resolved",
            160 * DAY,
            "Hello Demo,\n\nSupport ticket #5821 has been resolved. We corrected the duplicate charge and returned $12.00 to your original payment method.\n\nThe credit may take three to five business days to appear. Reply within seven days if the issue remains.\n\nSupport Team",
        ),
        mail(
            Inbox,
            "Jordan Lee",
            "Re: Moving boxes",
            200 * DAY,
            MOVING_BOXES_THREAD[0],
        )
        .thread(&MOVING_BOXES_THREAD),
        mail(
            Inbox,
            "Alumni Association",
            "Reunion save-the-date",
            400 * DAY,
            "Save the date for the Class of 2016 reunion.\n\nSaturday, November 14\n18:00 to 22:00\nRiverside Alumni Hall\n\nRegistration and hotel details will follow in August. Please update your contact information before June 30.",
        ),
        mail(
            Inbox,
            "Sasha Bell",
            "Scanned documents",
            520 * DAY,
            "Hi Demo,\n\nI scanned the signed lease addendum and the two receipts from the repair shop. The PDF has six pages in the same order as the originals.\n\nLet me know if you need a higher-resolution copy.\n\nSasha",
        ),
        mail(
            Inbox,
            "Old Mailing List",
            "Welcome to the mailing list",
            900 * DAY,
            "Welcome to the Riverside Makers mailing list.\n\nYou will receive workshop announcements, monthly meeting notes, and occasional requests for volunteers. Messages are usually sent twice a month.\n\nTo introduce yourself, reply with the projects or tools you are interested in.",
        ),
        mail(
            Drafts,
            "Riley Park",
            "Re: Draft proposal for the translation workflow",
            30 * MINUTE,
            "Hi Riley,\n\nI reviewed the latest translation workflow. The ownership section is clear now. I still want to discuss how emergency string changes enter the queue after the release cutoff.\n\nCould we cover that in Friday's review?\n\nThanks,\nDemo",
        ),
        mail(
            Drafts,
            "",
            "",
            3 * DAY,
            "Notes for next week:\n\n- confirm the dentist appointment\n- send the utility reading\n- ask Casey about Saturday\n\nThis unfinished draft intentionally has no subject or recipient.",
        ),
        mail(
            Sent,
            "Alex Rivera",
            "Re: Design review notes for the settings screen",
            20 * MINUTE,
            "Hi Alex,\n\nI made the final label changes and uploaded the approved settings mockup. The handoff includes focus states and notes for narrow windows.\n\nThanks for the careful review.\n\nDemo",
        ),
        mail(
            Sent,
            "Sam Chen, Priya Natarajan, Jordan Lee",
            "Re: Offsite agenda",
            3 * HOUR,
            "Hi everyone,\n\nI added the onboarding retrospective, customer interview themes, and technical risks to the offsite agenda. The final schedule is attached.\n\nPlease send dietary changes by Wednesday noon.\n\nThanks,\nDemo",
        ),
        mail(
            Sent,
            "Casey Kim",
            "Re: Lunch on Thursday?",
            2 * DAY,
            "Hi Casey,\n\nThursday at 12:30 works. I will meet you outside the noodle place near the station.\n\nSee you then,\nDemo",
        ),
        mail(
            Sent,
            "Harper Singh",
            "Recipe request",
            22 * DAY,
            "Hi Harper,\n\nCould you send me the lentil soup recipe you made last weekend? I especially want to know which spices you used.\n\nThanks,\nDemo",
        ),
        mail(
            Sent,
            "landlord@example.net",
            "Lease renewal questions",
            45 * DAY,
            "Hello,\n\nI received the lease renewal offer and have two questions before signing. Does the new rent include the storage unit, and can the renewal begin on October 1 instead of September 15?\n\nThank you,\nDemo",
        ),
        mail(
            Archive,
            "Project Updates",
            "First quarter retrospective summary",
            150 * DAY,
            "Hello team,\n\nThe first quarter retrospective is complete. We shipped three planned releases, reduced average review time from 2.4 days to 1.6 days, and closed 41 customer issues.\n\nThe main follow-ups are smaller release batches, earlier accessibility checks, and clearer ownership for migration work. Owners and dates are in the attached summary.",
        )
        .starred(),
        mail(
            Archive,
            "Alex Rivera",
            "Onboarding checklist",
            300 * DAY,
            "Hi Demo,\n\nHere is the onboarding checklist we used for the support team. It covers account access, security training, product walkthroughs, and the first-week check-in.\n\nThe checklist is a good baseline, but update the team-specific links before reusing it.\n\nAlex",
        ),
        mail(
            Archive,
            "Insurance Office",
            "Policy documents",
            450 * DAY,
            "Hello Demo,\n\nYour renewed renter's insurance policy is attached. Coverage begins June 1 and continues through May 31 next year.\n\nThe insured address and deductible are unchanged. Keep the declaration page with your lease records.\n\nInsurance Office",
        )
        .unread(),
        mail(
            Archive,
            "Taylor Brooks",
            "Re: Conference travel",
            600 * DAY,
            CONFERENCE_TRAVEL_THREAD[0],
        )
        .thread(&CONFERENCE_TRAVEL_THREAD),
        mail(
            Archive,
            "newsletter@example.org",
            "Year in review",
            700 * DAY,
            "This year, our community library welcomed 3,420 new members, hosted 186 events, and lent more than 210,000 items.\n\nDonations funded a larger children's reading area and 12 new public computers. Thank you to every volunteer, donor, and visitor who made the work possible.",
        )
        .leaves_list(Unsubscribe::Page(
            "https://library.example.org/newsletter/unsubscribe".to_owned(),
        )),
        mail(
            Spam,
            "Prize Department",
            "You may have won something",
            DAY,
            "Congratulations! Your address was selected for a possible promotional reward. Submit your personal details before midnight to check eligibility.\n\nThis fictional message exists only to demonstrate the Spam folder error state.",
        )
        .unread(),
        mail(
            Spam,
            "unknown@example.net",
            "Urgent account notice",
            4 * DAY,
            "Your account will supposedly close today unless you confirm it through an unfamiliar link.\n\nThis fictional message demonstrates suspicious urgency and is not a real account notice.",
        ),
        // Covers every rich-reader block without requiring a Proton account.
        mail(
            Inbox,
            "Bookings Team",
            "Your reading room booking",
            3 * HOUR,
            BOOKING_HTML,
        )
        .html(),
        // Filed in the folder the demo account made.
        mail(
            Inbox,
            "orders@example.com",
            "Receipt for your order #2291",
            5 * DAY + 4 * HOUR,
            "Thank you for your order.\n\nOrder #2291: one desk lamp, $38.00, and shipping, $4.50. Total paid: $42.50.\n\nThis fictional receipt needs no action.",
        )
        .in_receipts(),
        mail(
            Inbox,
            "Travel Desk",
            "Receipt for your train tickets",
            20 * DAY,
            "Hello Demo,\n\nYour payment of $64.00 for two train tickets has been received. The tickets are valid on the date printed on them.\n\nTravel Desk",
        )
        .in_receipts()
        .labeled(&[TRAVEL]),
    ]
}

const BOOKING_HTML: &str = r#"
<h1>Reading room booking</h1>
<p>Hi Demo, your booking is <strong>confirmed</strong>. The details are
<em>provisional</em> until you check in at the desk, and this fictional message
exists only to show how formatted mail is laid out.</p>
<h2>What to bring</h2>
<ul>
  <li>Your membership card</li>
  <li>The reference below, which is long enough that this item has to wrap onto
      a second line and keep its indent</li>
  <li>Something to write with</li>
</ul>
<p>Your reference is <code>RR-2026-0914</code>. The full house rules are on the
<a href="https://example.org/reading-room/rules">reading room page</a>, and the
<s>old third-floor entrance</s> is closed for the season.</p>
<blockquote>
  <p>Quiet study only. Group work belongs in the annexe.</p>
</blockquote>
<p>To cancel, reply to this message or run:</p>
<pre>booking cancel RR-2026-0914
booking list --upcoming</pre>
<hr>
<p><img src="https://example.org/floor-plan.png" alt="Floor plan of the reading room"></p>
<p>See you Thursday,<br>The Bookings Team</p>
"#;
