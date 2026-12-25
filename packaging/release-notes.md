**Woodshed** learns a part from a recording with you: it works out what the solo, the rhythm guitar and the bass play, teaches it phrase by phrase, slows it down, then listens to you play along and gives you a score. Everything runs on your computer. No account, nothing uploaded.

## What's new in this version

- **Follow the fingers.** Choose **Show → Fretting fingers** to see which finger to use. The tab and moving hand share one fingering plan. Slides keep the same finger, pull-offs prepare the next note and nearby fingers help with bends when free.
- **Notes where players play them.** The same note can be played in several places on the neck. Woodshed now chooses the way players do, checked on 221 guitar and bass recordings in which the string of every note is known. Of 100 notes in a bass line, 87 now sit on the string the player used (79 before). In a clean guitar solo it is 63 (53 before), and through an amplifier 51 to 53 (46 before). Bass lines stay in the first frets, and the hand no longer leaps across the neck because two notes ran into each other.
- **Match the recording's tuning.** On your own track, press the tuning next to the key (**Standard E ▾**). Lead and rhythm share the guitar tuning, the bass has its own. Woodshed then works the song out again. Opening another recording goes back to standard tuning.
- **Cleaner listening.** The listener checks brief pitch reversals, ringing chords and weak fragments at the edges of a held grip. The chord diagrams also cover dropped tunings and seven-string shapes more reliably.
- **Check weak guitar stems.** If separation loses much of the lead, automatic analysis can use the original mix and tells you when it does. The separated tracks remain available in the mixer.
- **Compare a lesson with video.** The command-line benchmark can now score string, fret and finger at selected times using a local `NAME.frames.json` file. Omit any finger you cannot see. The score shows a dash when no fingers were labelled. Woodshed still infers hand positions from audio. Different ways to play the same pitch can sound alike.

## New in 0.1.7

- **Play from anywhere to the end.** Press any spot on the timeline, or a note in the tab, and press play: the song goes on from there to its end, and the lesson, the neck and the phrase list follow. Pause and it waits right there. *Repeat phrase* is a switch of its own (L), off until you want it. Before, a song could only be played whole from its start, or one phrase at a time.
- **A hand that looks like a hand.** The fretting hand is drawn anew: fingers that grow out of the back of the hand in one piece, knuckles that bend the right way, fingers that make room for each other in a chord, soft light instead of hard bands. It bends strings the way guitarists do, with the ring finger and the middle finger helping behind it. It looks right in all three views, for left-handers too.
- **A calmer practice screen.** The tab and the neck stay in view and the explanations come below. Three controls do the work: play, repeat, speed. What used to be spread over rows of buttons is in two menus, **Show** and **Sound**. Any phrase, or everything from here to the end, can be played along with for a score, and the result says in words what to change.
- **Works beside a video.** The window can be as narrow as half a screen without anything overlapping or getting cut off.
- **One spelling.** The tip after a take calls a chord what the chart calls it (C♯m stays C♯m), and counts the strings of a bass from four, not six.
- **Small things that got in the way.** Escape closes the window that is open instead of stopping the music. Switches that are off can be seen. Sliders say what they are before the number, not after it.
- **If you come from an earlier version:** the space bar now pauses on the spot instead of stopping, the count-in is off until you switch it on, and the grey notes of the scale have moved to the **Show** menu.

## New in 0.1.6

- **A better sense of time.** Woodshed can now use a small model (12 MB, asked for first) that hears the beat and the first beat of each bar the way a musician does. On 25 real rock recordings it had never heard, the score for the beat went from 70 to 87 out of 100, and for the bar lines from 48 to 69. Get it from the tempo button at the top of the lesson (**138 BPM ▾**), or together with stem separation.
- **You have the last word on the tempo.** If the click feels twice too fast or too slow, press the tempo at the top of the lesson and pick half or double. The click, the bars and the lessons follow.
- **Licences in plain words.** Settings > Licences says what you may do with Woodshed, what is not allowed, and whose work it stands on. Before any download you see who made it and what its licence means for you, and every full text can be read offline in the app.

## New in 0.1.5

- **A click you can hear.** The metronome was mixed so softly that a loud recording buried it. It is now a proper woodblock, and the music ducks for an instant under each beat. The count-in follows the song's own beat and bar lines at the spot where the phrase starts, so it leads straight into the music. It also keeps time now: the beat is taken from the drums and the bass and held steady, where it used to be pulled about by the solo. Click the speed (75%) to pick one directly.
- **A more lifelike hand.** The hand on the neck is now modelled on a real one: three joints per finger with an adult's proportions, fingers that arch over the strings, knuckles and wrist that move forward to reach the low strings and drop back for the high ones, a thumb behind the neck. It is see-through, so the notes stay readable under it.
- **Player's eye, from where your eyes are.** The view used to be a fixed drawing that looked the same at every fret. It is now a real camera about half a metre from a neck of true dimensions (guitar, seven-string or bass), so frets lean away by the nut and straighten out up the neck, the way you see them.

## New in 0.1.4

- **A hand on the neck.** A big, friendly fretting hand now plays along on the neck, with the same fingering as the tab. It glides to each position just before it is needed, and the right finger (numbered 1 to 4 on its tip) presses each note as it sounds. Hammer-ons, pull-offs and slides move the way a player's fingers do, and on the chord page it holds the chord shape, barre included. Switch it off with **Hand** (F) to read the labels underneath.
- **The neck follows the whole song.** Playing the whole track, the lesson, the neck and the phrase list now move to the phrase being played. Before, the neck stayed on the phrase you had picked and looked frozen. Pressing play also brings the neck into view.

## New in 0.1.3

- **Odd meters counted the way players count them.** A riff in 7/8, 5/8 or 11/8 is now counted in eighths and grouped the way it is played: "7/8 (2+2+3)", counted "1-2, 1-2, 1-2-3". The bars, the strum pattern and the chords follow the real bar line, and the lesson tells you how to count it out loud.
- **Solos that follow key changes.** In a song that changes key, each phrase of the solo is taught in the key it is played in: its scale, its note names and degrees, its position on the neck. The phrase where the key moves is marked **Key change → G minor**.
- **Pumping bass lines.** A bass playing the same note in steady eighths (the indie and punk staple) is now heard as eight notes, not one long one.
- **Guitars panned left and right.** When two guitars play different parts, one in each speaker (The Strokes, many indie and rock records), Woodshed works out each side on its own and offers **Left guitar** and **Right guitar** next to **Both sides**, each with its own tab and lesson.

## New in 0.1.2

- **Fingerings a hand can play.** Every note is placed where a real hand reaches it: comfortable stretches, hand shifts that fit the tempo, chord notes on separate strings, and hammer-ons and pull-offs kept under the fingers on one string. No more impossible jumps. Each phrase now usually fits one hand position, and the lesson says where to put your index finger.
- **A truer bass line.** When the bass is read from the full mix, Woodshed checks that a bass is actually playing, so a guitar solo no longer turns up in the bass tab. A note on the Bass page offers one-click stem separation for the exact line.
- **The song's chords, in plain words.** Every part (solo, rhythm or bass) opens with the song's key and chord progression, what it sounds like, and your job over it: the shapes to learn, the roots to land, or the safe notes to aim for. The theory is one click away for the curious. All three parts now agree on one key for the whole song.
- **Guitars on their own.** Stem separation now gives six stems (drums, bass, **guitars**, **keys**, vocals, the rest), so a guitar part is analysed and played back without the keyboards, and *Focus on my part* brings forward just the guitars. The new separation model is a smaller download (115 MB); the old one is removed to free space.
- **Twin guitars.** When two guitars play a solo in harmony, a third or a sixth apart (the Iron Maiden sound), Woodshed hears both and offers **Guitar 1** (the upper line) and **Guitar 2** (the lower line), each with its own tab, lesson and play-along score.
- **Ready for progressive music.** Woodshed was tested on what bands like Dream Theater throw at it, all with music written for the tests: 16th notes at 180 BPM, sextuplets, sweep arpeggios, chromatic runs, harmonised runs, guitar and keyboard in unison, songs in 3, 5 and 7, tempo changes and key changes. It now:
  - **follows key changes:** the chord card says "E minor → G minor", gives each key its own chords, and tells you how many frets to move your shapes when the key moves;
  - **follows tempo changes:** each section gets its own beat grid, so the counting and the bars stay right after the band speeds up;
  - **counts odd meters:** a riff in 5/4 or 7/4 is charted in bars of five or seven, with the strum pattern to match;
  - **knows seven-string guitars and six-string basses:** new tunings for a 7-string (standard B, drop A) and a 6-string bass, with the low B heard and fingered.
- **Turn the neck.** Next to *Across* and *Player's eye* there is now **Upright**: the neck standing up, nut at the top, like a guitar held in front of you and every chord chart. Press **V** to switch views.
- **Left-handed.** Settings > Your instrument > **Left-handed** (or the **H** key) mirrors every neck view to match your guitar.
- **A cleaner look.** A redesigned interface with clearer type, a timeline you can click to jump between phrases, and a **Sound** menu: the original track, *Focus on my part*, or *Band without me*.

## Which file do I download?

| Your computer | Download | Then |
|---|---|---|
| **Windows** 10 or 11 | [`Woodshed-windows-x64-setup.exe`](https://github.com/{{REPO}}/releases/download/{{TAG}}/Woodshed-windows-x64-setup.exe) | Open it and follow the steps. No administrator password needed. Woodshed appears in the Start menu. |
| **Mac** (Apple silicon or Intel), macOS 11 or later | [`Woodshed-macos.dmg`](https://github.com/{{REPO}}/releases/download/{{TAG}}/Woodshed-macos.dmg) | Open it and drag **Woodshed** onto **Applications**. |
| **Ubuntu, Debian, Mint, Pop!_OS** | [`woodshed-linux-amd64.deb`](https://github.com/{{REPO}}/releases/download/{{TAG}}/woodshed-linux-amd64.deb) | Double-click it to install with your software centre. |
| **Other Linux** | [`Woodshed-linux-x86_64.AppImage`](https://github.com/{{REPO}}/releases/download/{{TAG}}/Woodshed-linux-x86_64.AppImage) | Make it executable (right-click, Properties, Permissions), then double-click it. |

### The first time you open it

Woodshed is free and not signed with paid publisher certificates, so your system asks whether you trust it the first time you open each new version:

- **Windows:** if a blue "Windows protected your PC" box appears, choose **More info**, then **Run anyway**.
- **Mac:** if macOS says it cannot check the app for malicious software, open **System Settings > Privacy & Security**, scroll down and choose **Open Anyway** next to Woodshed. You only do this once.
- **Mac:** on your first play-along, macOS asks for microphone access. Allow it so Woodshed can hear your instrument.

### Before your first play-along

Open **Settings** and press **Measure** next to Latency. Woodshed plays ten clicks and measures the delay of your sound card, so it never marks you late for your equipment. With an audio interface and headphones, strum muted strings on each click; with a microphone, just let it listen.

### Updates

Woodshed can tell you when a new version is out (it asks on first start; change it in Settings > Updates). Its **Download** button fetches the right file for your system. Install it over the old one: your settings and downloaded models are kept.

### Removing it

- **Windows:** Settings > Apps, find Woodshed, Uninstall. Tick "Delete the application data" to remove the downloaded models too.
- **Mac:** drag Woodshed from Applications to the Bin.
- **Linux:** remove it in your software centre (or `sudo apt remove woodshed`), or delete the AppImage.

To remove the downloaded separation model and your settings on any system, use **Settings > Your data > Remove my data** in Woodshed before uninstalling.

## For the technically curious

- `woodshed-cli-*` archives hold the command-line tool (`woodshed analyse`, `separate`, `score`).
- Built from {{SHA}} by this repository's release workflow. Check that a file came from here: `gh attestation verify FILE --repo {{REPO}}`. Checksums are in `SHA256SUMS`.
- The models (separation 115 MB, beat 12 MB) are downloaded only when you ask for them, after you agree.

## What you may do with it

Practise, learn, teach yourself, study, and use it in schools and non-profits, all for free. Making money with it is not allowed: no selling it, no charging people to use it, no paid lessons or studio work with it. That is the short version of the PolyForm Noncommercial License 1.0.0, which is what counts. If Woodshed helps you, you can support it through GitHub Sponsors.
