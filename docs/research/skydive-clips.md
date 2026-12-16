# Skydive clips: frame-by-frame notes

Source: six clips in /Users/xo/.claude/uploads/17711ed0-d94c-46f8-9353-c631872a50e2/ (ids 8676 to 8681).
Method: ffmpeg frames (1 fps, 2 s contact sheets, 2x crops of the pill), read by eye. Audio was NOT transcribed (no speech tool used). Dialogue below comes from the burned-in captions.

## Read this first (what the clips really are)

- All six are OpenAI promo cuts of one studio session (three people on a sofa, a MacBook, ChatGPT "Skydive"). They are 720x900 portrait, not 1280x720. Top third = studio shot, middle = big caption (title, then subtitles), bottom = the screen recording of the Mac.
- They show CAPABILITIES. None shows an error message, usage-limit notice, plan gate, permission prompt, or refusal. Every limitation below is therefore an inference (marked "inferred") or a thing visible in the footage (marked "seen").
- Screen clock in all clips reads "Mon Dec 14", 11:02 to 11:16 AM. Desktop has a blue wavy wallpaper, a Dock with Finder, Launchpad, ChatGPT, Chrome and a few others, and a "Videos" folder icon top right.
- Names in captions: Ari, Luke, Ryan (the three presenters). Not relevant to the product.

## Common UI (seen in every clip)

- Skydive indicator: a small pill centred at the top of the screen, just under the menu bar, with a blue/violet blob (a soft flower-like orb, animated) sitting on top of the pill.
  - Idle/voice state: pill text "Listening" plus a small black circle with a white ring (looks like a stop/record-style button, guess: stop).
  - When it is doing a task the pill text becomes a short task title: "Clock illustration", "Move seconds hand", "Rock-paper-scissors score", "Play 2048", "Play 2048 autonomously", "Draft email to Andrew Hanly", "Collaborative Excalidraw sketch". In the 8676 clip it reads "Working" while a reply bubble is shown.
  - The pill sits above whatever app is frontmost (it floats over Chrome's toolbar, Photo Booth's title bar, Illustrator's top bar). It is small (about 90 px wide on the 720 px frame).
  - Text in the pill fades between lighter and darker (appears to pulse while working). The orb distorts/blurs while the model changes state.
- Cursor: a normal macOS arrow, black with white edge, small. It moves smoothly in curves between targets, so it looks like a separate synthetic cursor drawn by Skydive (guess: not the user's real mouse; no user hand is seen on the trackpad).
- It acts on the real, visible apps (Chrome, Photo Booth, Illustrator). It does not use a hidden browser or a virtual machine. Apps show their normal windows while it works.
- Voice is the main input. Speakers talk and it reacts without any text box. A text reply, when there is one, is a black rounded speech bubble on the desktop with a dot after it (a "tail" dot, like a chat bubble).
- Menu-bar icons right of centre are purple/blue (several highlighted), probably Skydive status items (guess).

---

## Clip 8676 (13 s): "Say hello to Skydive in ChatGPT ->"

Title card text: "Say hello to Skydive in ChatGPT ->" (the arrow is part of the title).

Timeline (2 s per contact-sheet tile):
- 0 s: ChatGPT Mac app, light window. Empty state: icon and "What should we build?". Bottom composer: chips "This computer" and "Choose project"; input "Ask for approval"; model label "GPT-6.3 Astra Light" (shown as "GPT-6.3 Astra" plus "Light"); a mic icon and a round blue voice button on the right. Sidebar: "Projects: No projects", "Recents: No chats". The "ChatGPT" app menu is open: About ChatGPT, Settings..., Check for Updates..., Log Out, Services, Hide ChatGPT, Hide Others, Show All, Quit ChatGPT. The cursor is hovering a highlighted row near "Show All" (exact row not legible; guess: that is where the Skydive start entry is, or it is just the menu being scrubbed). A presenter reaches over to the laptop at this moment.
- Right at the start the pill already says "Listening" at the top centre of the ChatGPT window.
- 2 s: ChatGPT window gone, bare desktop (wallpaper and Dock only). Pill "Listening". So Skydive runs outside the ChatGPT window, over the desktop.
- 4 s: a small black bubble appears under the pill: "Yes, I can hear you" (white text) with a dot after it.
- 8 s to 10 s: the same bubble, text turns red ("Yes, I can hear you" in red on black), still small.
- 12 s: bubble grows large (about 3x) with red text; the pill label changes from "Listening" to "Working"; a dotted rectangle outline surrounds the bubble area (looks like a selection or "region" box, guess: it marks the area Skydive just drew or is editing).
- The text colour change and the size change are the only visible reaction: the clip appears to show Skydive being asked to change the colour of its on-screen words (guess, based on what is visible; the caption is only the title).

UI elements: pill with Listening/Working, speech bubble, dotted region box, desktop with no Skydive window at all.

Limitation/behaviour shown: it is voice first, needs no ChatGPT window open once started; it renders its own text on the desktop (so it is a visible overlay, not a chat panel). Nothing about limits.

Competitor angle: a free app can do the same overlay (a borderless transparent window with a blob and a pill). The "Show All"/menu-bar start path suggests Skydive is launched from the ChatGPT app menu; MarsMelo can be a menu-bar item with a global hotkey and works with no main window.

---

## Clip 8677 (27 s): "Rock, paper, scissors"

Apps: Photo Booth (camera view of the two presenters on screen), plus the Desktop.

Captions in order (approx time): 
- 0 s "This is Luke. Can you put a label above his head?" Photo Booth open, live camera. Pill "Listening". 
- 2 s "And this is Ryan." A text label "Luke" with a black dot is drawn ABOVE Luke's head on the camera picture (an overlay drawn by Skydive over the Photo Booth window, not inside the camera image).
- 4 s "You can also give us a score of zero." Labels now read "Ryan" and "Luke" with dots, then "Ryan 0" and "Luke 0".
- 6 s "And then if Luke wins rock, paper, scissors," pill label becomes "Rock-paper-scissors score". 
- 8 s "I want you to take a photo without a countdown." The cursor goes to the red shutter button at the bottom of the Photo Booth window. (Photo Booth normally counts down 3-2-1; the user asks to skip it, which implies the default has a countdown.)
- 10 s to 14 s: the presenters play ("All right, you ready? On shoot." / "Rock, paper, scissors, shoot!"). The red shutter button shows a tiny cursor/hand on it. A photo thumbnail appears at the bottom right of Photo Booth (the strip of captured photos).
- 16 s "All right, let's do it again." Score reads "Ryan 0, Luke 1": the label was updated after the first photo (Skydive looked at the photo and judged the winner).
- 18 s "Can you draw the winning move on screen also?" 
- 20 s "Sounds good to me." On the right of the desktop a hand-drawn outline appears with a text label (first "Scissors" then later "Rock"): a sketch of the winning hand plus a word and the black dot (the same dot as the label style).
- 22 s "Rock, paper, scissors, shoot!" then a white/blank frame at about 22 s (the screen recording shows a white flash or a blank window for a moment, guess: shutter flash of Photo Booth, which does flash the screen white when a photo is taken).
- 24 s to 26 s "All right, Luke, you're way too good at this." Score reads "Ryan 0, Luke 2". The drawn hand sketch on the right shows an outline with label "Roc" then "Rock" (the label is being typed).

UI elements seen: Photo Booth window with red shutter button and thumbnail strip; overlay labels in a small plain sans font (black text, small black dot after the text); score label updates in place; pill title "Rock-paper-scissors score"; drawn sketch with a word label on the desktop.

Limitations/behaviours:
- Seen: the labels are static overlays placed at the first position; when the presenters move (they lean forward in frames at about 6 to 8 s) the labels stay where they were put. They do not track faces. Inferred: no object tracking.
- Seen: the winning move is detected only after a photo is taken, not continuously, and it needs the user to say "take a photo". The loop is: capture, read the photo, update the score. A delay of a couple of seconds is visible between the photo and the score change.
- Seen: the first request for "take a photo without a countdown" is needed because the app's own countdown exists; Skydive does not bypass app timing.
- Inferred: it needs Camera permission for Photo Booth (that is the app, not Skydive) and Screen Recording permission for Skydive; no permission prompt is shown in the clip.
- Inferred: the drawn sketch is a quick vector/bitmap, low detail (a loop outline, not a clear hand).

Competitor angle: a free agent can add a face tracker for labels (Vision framework), skip photos and judge live frames, keep a persistent scoreboard, and draw with real vector overlays (SwiftUI/CALayer) that can be edited or dismissed.

---

## Clip 8678 (54 s): "A drawn clock that tells time"

App: Adobe Illustrator ("Adobe Illustrator" shown in the title area, document "Untitled-1 @ 133.33 % (CMYK/Preview)" then renamed "Swiss Railway Clock.ai @ 133.33 % (CMYK/Preview)").

Timeline:
- 0 s: blank white artboard. "Could you draw a clock?" Pill "Listening".
- 2 s: "Like maybe something that you'd see in a school?" A circle appears with Illustrator's smart-guide cross and a tooltip; pill "Clock illustration". The bottom status bar shows the Ellipse tool hint ("Click and specify the dimensions to create an ellipse / Shift+Drag to draw a circle").
- 4 s to 6 s: the circle is drawn (thin black stroke). "Yeah, thinking like numbers."  The Type tool is selected ("Lorem ipsum" placeholder text appears at the cursor for a moment, then the numbers are typed). 
- 8 s to 14 s: numbers are typed one by one: 12, then 1, 2, 3, 4, 5, 6, 7 and so on. Each is a separate click and type; the cursor moves around the dial. "Although I'm sure you can figure it out." "Yep." "All right, add the numbers faster." Skydive speeds up after being told.
- 16 s to 22 s: all 12 numerals done; "Yep. And hour hand, minute hand." At about 22 s the screen shows Illustrator panels: Properties, Comments, Layers, Libraries tabs and a Character panel with a colour swatch box (the app UI zoomed in); a red notification-like box at lower right (text unreadable; guess: Illustrator's own message). Two hands are drawn with the Line Segment tool. A small green line and a pink/red tick appear (the smart-guide and the seconds hand in progress).
- 24 s: "And can you make that the current time?" A thin hour hand and minute hand set, with a second hand coloured red/pink.
- 26 s to 28 s: "Great." Hands adjusted with a direct-selection tooltip.
- 30 s: new artboard layout. Left column of three text hints: "Add fine minute ticks", "Refine hand shapes / Hour shorter & wider", "Add a solid hub cap". Right column: a small gray reference image titled "Swiss railway direction" with a ticked list: "Bold bars, not numerals", "Broad black hands", "Red seconds paddle". This is a reference/mood-board the presenter pasted, not made by Skydive. The clock on the artboard is turned into a Swiss railway clock: bar ticks, thick black hands, red seconds hand with round paddle. "And I think another fun thing to do would be..."
- 36 s to 40 s: "Can you keep the time, still be the current time, but can you move the seconds hand?" "Just move it in the tools in Illustrator." Pill "Move seconds hand". Skydive opens Object > Transform > Rotate: a dialog with an Angle field, Options, Preview, and buttons Copy, Cancel, OK. 
- 42 s to 44 s: "The really neat thing about Skydive is Skydive is aware of the passage of time. And this is really great for real-time applications." The seconds hand is rotated again and again via the dialog (the rotate dialog appears several times and the red hand sweeps, now with a purple/magenta line and handle visible).
- 46 s to 50 s: "So it can take a clock in Illustrator." The seconds hand points around 9 o'clock with a purple selection handle, and "Move seconds hand" pill. "This is great. Cool."

Limitations/behaviours:
- Seen: it types the 12 numerals one at a time (slow) until told "add the numbers faster". Initial pace is slow.
- Seen: hands are drawn first at a wrong/placeholder time then set; the user has to ask "make that the current time". 
- Seen: the clock does not run by itself. To move the seconds hand it must open Rotate and apply it repeatedly, step by step. The presenter says Skydive "is aware of the passage of time", so it follows the real clock when moving, but every tick is a manual tool action. Inferred: it cannot create a running live clock; it just updates it per command.
- Seen: the model needs the user to name tools ("move it in the tools in Illustrator") when asked to keep time: pressed to use the app's own tools instead of a quicker route.
- Inferred: uses a real app UI so it is subject to dialog timing and focus; the Rotate dialog flickers in and out.

Competitor angle: expose a real script bridge (Illustrator ExtendScript / UXP, or AppleScript, JavaScript for Automation) so the clock hands are updated by one script call instead of GUI clicks; run a timer/loop for a truly live clock; batch typing of numerals instead of 12 click+type cycles; show a ghost trail of intended actions.

---

## Clip 8679 (20 s): "2048 at full speed"

App: Chrome on play2048.co ("2048 - Play the Free Online ..." in the tab, address "play2048.co"; an "Ask Gemini" button and a "DEMO" profile chip appear in the toolbar; Chrome has an "Install" chip).

Timeline:
- 0 s: caption "Down." Score 24, Best 2800. The board is a 4x4 grid with tiles (4, 8, 4, 2...). Pill "Play 2048". Cursor sits over the board.
- 2 s to 4 s: "Okay, so, Skydive, can you actually play the game yourself?" Score 32, then 48. Tiles moving (arrow keys, presumably; no key overlay is shown).
- 6 s: "I can do better than that." Score 68. Pill label now "Play 2048 autonomously".
- 8 s: "Yeah, can you go faster?" Score 140. 
- 10 s: "Can you go even faster?" Score 188.
- 12 s: "Yeah, go as fast as you possibly can." Score 244.
- 14 s: "Show us how fast you can go." Score 460.
- 16 s: "Okay, pretty good." Score 544, board shows 64 tile and 32, 16, 8s. The clip ends on a 64 as the biggest tile (not close to 2048; Best remains 2800).

Limitations/behaviours:
- Seen: first moves are slow (score 24 to 68 over the first 6 s of footage); the presenters have to ask three times for more speed ("faster", "even faster", "as fast as you possibly can").
- Seen: the board is not played to a high tile: the biggest tile in the whole clip is 64; score only reaches 544 in about 16 s. So the "full speed" title is a speed demo, not a skill demo.
- Seen: it can hold voice instructions while playing (it keeps playing while it listens and changes speed on request).
- Inferred: speed is bounded by screenshot->model->key loop; the game in the clip moves at roughly 3 to 6 moves per second at the top speed (guess from score growth).

Competitor angle: for games and repeated actions, let the agent bind a fast local loop (a few cheap model calls, then batch key presses), or call page JS (via Chrome DevTools) to read the board directly and run a proper 2048 solver; show moves/s in the pill.

---

## Clip 8680 (34 s): "An email in Comic Sans"

App: Chrome with Gmail (account page title "Drafts (1) - sky.dive-demo@..."; Gmail "Active" status chip; a "DEMO" profile chip). The pill lives at the top centre over the Chrome tab strip.

Timeline:
- 0 s: caption "Can we add some crazy fonts?" A compose window (draft titled "Skydive") is open in the lower right: To "Andrew Hanly (theaicompany.org)" (an address shown in parentheses), subject "Skydive", body "Hey Andrew, It's been a while since we caught up. I'd love to show you something new we're working on that is really, really exciting. Speak and screens respond / A hand guides the cursor's path / Skydive lifts our thoughts. When are you free to see Skydive?" Toolbar font box reads "Sans Serif". Pill earlier "Draft email to Andrew Hanly".
- 2 s: "Let's see some Comic Sans in the email." The draft is saved and goes to the Drafts view ("Draft saved"; the draft row shows "Skydive - Hey Andrew, It's been a while since we caught up...").
- 4 s: "Some big Comic Sans." Some lines are selected (blue highlight).
- 6 s: "Can you make each paragraph its own font?" Font box reads "Comic Sa..." then the font dropdown opens: Sans Serif, Serif, Fixed Width, Wide, Narrow, Comic Sans MS, Garamond, Georgia, Tahoma, Trebuchet MS, Verdana (list as read from Gmail's menu).
- 8 s: "And a different size." Size menu / "Wide". Skydive picks Wide, Trebuchet MS for the last line, bigger text.
- 10 s to 12 s: "Really go crazy with it." Paragraphs get different fonts and sizes (bold, small, large; "Wide" for one block; "Trebuchet" for the question line). Pill remains "Listening" or "Working" in turns.
- 14 s: "Okay, definitely the best email I've ever seen." (laughter).
- 16 s: "Can you sign it Ari, Luke, and Ryan?" Skydive adds a signature "Ari, Luke and Ryan" (selected in blue at the bottom).
- 18 s: "With an Oxford comma." Signature changed to "Ari, Luke, and Ryan" in small Garamond. 
- 20 s: "Thank you, Ari. You're welcome."
- 22 s: the cursor hovers the blue Send button and a black tooltip appears: "Tab to send email now" (from Skydive, not from Gmail; it has a small black dot icon at its left, looks like a Skydive hint).
- 24 s: "You can see it was waiting"; 26 s: "to send the email until we confirmed as well." Skydive stops at Send and waits.
- 28 s to 32 s: after the user confirms, the email is sent: the drafts list becomes empty ("You don't have any saved drafts. Saving a draft allows you to keep a message you aren't ready to send yet.") and Gmail's bottom-left toast reads "...ge sent  Undo  View message  X" (i.e., "Message sent").

Limitations/behaviours:
- Seen (important): it pauses before the irreversible action. The Send click needs a confirmation from the user ("until we confirmed"). Hover tooltip "Tab to send email now" suggests a keyboard confirmation (press Tab) to approve the send. Note: this was voice-narrated ("You can see it was waiting"), and a Tab key hint is a guess about the key being the confirm key.
- Seen: formatting is applied through Gmail's own toolbar (font drop-down, size drop-down), not through code. Each paragraph needs its own select + dropdown.
- Seen: needs the draft to exist first, Skydive had written the email earlier ("Draft email to Andrew Hanly").
- Inferred: it can write into a real mail account, so it needs the user to have granted it access to a signed-in browser. The "DEMO" profile chip tells us this is a demo account (the page title contains "sky.dive-demo").

Competitor angle: give the user a clear confirm step with a visible, labelled pill ("Press Tab to send / Esc to cancel"); log every side-effect; support undo; use Gmail API or AppleScript rather than click the toolbar for each paragraph; keep a per-site allowlist for destructive actions.

---

## Clip 8681 (58 s): "Drawing as you talk"

Apps: Gmail (leftover, "Message sent" toast), Spotlight, Chrome on excalidraw.com.

Timeline:
- 0 s: caption "Can you close this and open Excalidraw?" Gmail Drafts is empty; toast "...ge sent  Undo  View message  X" at bottom left. Pill "Listening".
- 2 s: Chrome gone; Spotlight bar shows "Spotlight Search" (with the pill "Listening" overlapping inside it). It opens Excalidraw via Spotlight, then Chrome.
- 4 s: caption "And then now, can you sort of just draw what we talk about?" Excalidraw welcome screen: logo "EXCALIDRAW", text "Your drawings are saved in your browser's storage. Browser storage can be cleared unexpectedly. Save your work to a file regularly to avoid losing it.", menu items Open, Help, Live collaboration..., Sign up. Top bar shows "Hi, Sky" (a profile greeting, guess) and "Try Excalidraw+ 14-day free trial".
- 6 s: pill "Collaborative Excalidraw sketch". A diagram: a green box "Skydive" at top with three lines to yellow "Speed", blue "Audio understanding", pink "Video understanding"; and a text note "Work together at the same time". Captions: "The model, the network, and the client all have to perform at incredible speeds."
- 8 s to 12 s: the diagram is scrolled; boxes get redrawn: "Model", "Network", "Client" (yellow boxes) appear. Caption "the entire system slows down." "So as you can see it acting, looking at the screen and taking in new input, it's also reasoning at the same time."
- 14 s to 20 s: connectors drawn from "Speed" to Model/Network/Client; a red text note appears: "Any one slow -> entire system slows". Caption "This is a frontier reasoning model. And for everything to be this fast creates just an absolutely magical interactive experience that wasn't possible before now."
- 24 s: "Model" box renamed "Frontier reasoning model". The whole diagram is moved to centre; text becomes "Work together at the same time / Acts + sees screen + takes input + reasons".
- 26 s to 34 s: "In terms of the audio understanding, the model is getting native audio directly into the frontier model, interleaved with the thinking." A new blue box "Native audio" appears on the left, then "Native audio from user".
- 36 s to 40 s: "It's also getting a stream of video from the computer desktop, interleaved with the thinking and the audio." A pink box "Video stream from screen" appears; text "Interleaved with thinking" between the boxes.
- 42 s to 50 s: "So the model gets new information from the user, it can see the screen, and it can think and perform actions, all tied very tightly together, which creates this very, very low latency, incredible experience that we're having right now." The note text edits to "Tightly tied together + at the same time". Cursor is a small arrow floating to the right of the diagram.

Limitations/behaviours:
- Seen: it was asked to draw while the presenter talks; boxes appear a few seconds after the words are spoken (visible lag of about 2 to 4 s per box), and the layout shifts or is redone midway (boxes moved, texts rewritten), i.e. the diagram is not stable.
- Seen: small text, boxes with slightly overlapping connectors; the final drawing is clean but crowded.
- Seen: it opens apps via Spotlight, then handles Excalidraw's own tools (box tool, colours from the side panel: Stroke, Background, Fill, Stroke width, Stroke style).
- Stated by presenters (claim, not measured): native audio plus a video stream of the desktop fed into a frontier reasoning model; "very low latency". No numbers are shown.

Competitor angle: use Excalidraw's file format (JSON) or API to push whole shapes without GUI clicks; keep shape ids so later changes edit rather than redraw; live transcribe locally for instant text. A free tool can run streaming speech-to-text on-device (Apple Speech or whisper) with screenshot-diff vision for lower cost.

---

# Limitations of Skydive seen in these clips (ranked)

1. (seen) Speed is uneven and has to be coaxed: 2048 starts slow and needed three "go faster" prompts; the clock numerals were typed one by one until told "add the numbers faster". Biggest weakness for anything loop-like.
2. (seen) Everything goes through the GUI, one click/keystroke at a time: no script bridge. The seconds hand is moved by reopening Illustrator's Rotate dialog repeatedly; no live running clock (inferred).
3. (seen) Irreversible actions are gated: it stops at Gmail "Send" until the user confirms (tooltip "Tab to send email now"). Good for safety, but costs a manual step.
4. (seen) Overlay labels in Photo Booth do not track people; judgment of the game happens only after a photo, with a visible delay. Needs "take a photo without a countdown" because it cannot bypass the app's timer.
5. (seen) Drawing output is unstable and slow: Excalidraw boxes appear seconds after speech, layout is redone, texts rewritten.
6. (seen) Per-paragraph formatting requires many dropdown actions; the final email is garish by request but shows no bulk-style command.
7. (inferred) Only works on a Mac desktop with visible apps; one task at a time; no sign of background/parallel work in these clips.
8. (inferred) Needs a signed-in demo account and screen/camera/mic permissions; the demo accounts ("DEMO" profile, "sky.dive-demo") imply the real flow is controlled by what is already logged in.
9. (not shown) No usage limit notice, plan gating, refusal text, error message or permission dialog appears in any of the six clips. Check other material for those.

# UI patterns worth copying

- A tiny floating pill at top centre, under the menu bar, always above all apps: orb + one short state word ("Listening", "Working") + a stop button.
- When working, the pill shows a 2 to 4 word task title that the model chooses ("Clock illustration", "Move seconds hand", "Play 2048 autonomously", "Draft email to <name>"). It is a free progress log, readable on a recording.
- A separate, visible agent cursor (normal arrow, smooth curved motion) so the user can follow every action; it does not hijack the user's own pointer (guess).
- Speech bubble on the desktop for short answers, with a trailing dot; text size and colour changeable by voice.
- Overlay drawings and labels directly on the desktop (names above heads, scores, hand sketch), dismissible and updatable in place ("Ryan 0" to "Ryan 1").
- Confirm-before-irreversible: a visible tooltip at the target ("Tab to send email now") and a wait until the user approves; Gmail's own Undo toast stays available.
- Voice-first with no chat window; the main app can be closed and the agent keeps listening.
- "Make it faster" as a user-controlled speed dial; label the speed in the pill.
- Use the app's native tools so that the user can take over at any moment (they just see normal Illustrator/Gmail/Excalidraw).
- Open apps through Spotlight like a person would ("close this and open Excalidraw").
- Light-blue glassy orb + soft rounded pill with a thin shadow: matches the MarsMelo "Skydive feel" direction (grayscale only for the settings window).
