# Launch video: notes (not started)

Status: **research only.** Start building only when Amal says "start", and use Opus 5.5.

## The reference video
`/Users/xo/.claude/uploads/17711ed0-d94c-46f8-9353-c631872a50e2/bb4ce35c-8682.mp4`: a 30 s, 1280x720, 30 fps launch film in the style of a modern AI-app launch (Lovable-like), with music. What makes it feel premium, beat by beat:
1. Soft gradient wash + a tiny logo mark reveal.
2. Kinetic text with a typing caret ("That's where everyone qui|"), big clean sans.
3. Giant gradient wordmark with a prompt box sliding in under it.
4. A dashboard mock zooming back into a 3D cloud of floating UI cards.
5. A glowing arrowhead cursor clicking through a glass "Sign in" card on a blurred blue-to-pink gradient.
6. A floating tool palette (select, text, pen, comment) with the active tool highlighted.
7. A real-looking site hero with live-editing overlays: selection box with a "Header" tag, colour picker, button handles.
8. Dark end card with the logo and a glow.
Common ingredients: one idea per beat (1.5-3 s), real-looking UI (not boxes), a glowing cursor as the through-line, big type, blurred gradient light, spring easing, tight cuts on the music, restraint.

## Tools and skills people use (checked 2026-12-16)
- **HyperFrames (HeyGen), open source, Apache-2.0.** Video written as plain HTML + GSAP, rendered to MP4. Skill: `npx skills add heygen-com/hyperframes`. Free for commercial use. Very trending for Claude Code launch films; its site shows community launch videos. Closest match to our stack (we already build HTML + GSAP sites). A HyperFrames connector also exists in this session.
- **Remotion** (React video). Skill: `npx skills add remotion-dev/skills`. Editable, live preview studio. Needs a paid company licence for teams of 4 or more.
- **Claude Code + plain HTML frame-stepping.** Claude writes one HTML page where every frame is a function of time, headless browser screenshots each frame, ffmpeg makes the MP4. Any look (Canvas, SVG, Three.js, shaders). Free skills for this exist (awesomeclaude.ai/claude-motion-graphics).
- **Claude Motion** (official, Team/Enterprise beta, `/motion`): animates charts/text/images from attachments, exports MP4. Not available on Pro/Max and no custom UI scenes, so poor fit.
- **Canva and Figma connectors** in this session (Canva `create-video`, Figma motion tools) can assemble clips and stills.
- Community skill packs (e.g. `claude-remotion-skill` on GitHub) and Instagram "18 free repos" style lists mostly repackage the above.

## Plan when started
1. Frame-by-frame study of the reference (extract frames, list beats and timings).
2. Write a 30-45 s storyboard for MarsMelo: ask → cursor glides → instant "open Spotify" → Mail email with the Sending in 3 Cancel pill → call mode pill → "Free. Open. Yours."
3. Build in HyperFrames (HTML + GSAP) from our real UI (app screenshots, the sky-blue glass look, the navy tailless glowing cursor, logo cloud), 1920x1080 plus a 9:16 cut for reels.
4. Music + soft UI sounds (synthesised or licence-free), captions, render, review frames, iterate.

## Frame-by-frame study (2 fps, all 60 frames read)
- 0-3 s: tiny words appear one by one on warm cream ("Getting an … idea"), a 3D glossy flower blob blooms behind them on black, then shrinks into an inline emoji-sized icon inside the sentence ("is ✿ easy"). Type: bold geometric sans, small, centred, lots of space.
- 3-6 s: a glossy 3D "?" bounces in behind "Executing it?"; a typing caret deletes and retypes "That's where everyone quits"; the last word turns gradient and a warm blurry gradient blob rises from the bottom.
- 6-8 s: black; a glossy 3D heart logo flips in, slides left as the wordmark wipes in with a gradient; cut to a giant gradient wordmark on cream with the prompt box rising over it.
- 8-11 s: hard zoom into the prompt box; "Build me a fitness tracking app" types in; the glowing arrowhead cursor glides to the send button, presses it; the camera dives INTO the cursor tip (match cut through the cursor into black).
- 11-15 s: a real dashboard fades up on black, pushes in, then pulls back into a 3D cloud of 30+ floating real UI screens with orbiting cursors; parallax and depth of field.
- 15-18 s: blurred blue-pink gradient; dark prompt pill types "Add user authentication with login and signup"; press → the pill morphs into a glass Sign in card; cursor fills email/password; button turns into a gradient progress bar and a check mark.
- 18-20 s: black; a single chat icon expands into a floating tool palette (select, text, pen, comment); the select tool lights up; an iris wipe in a soft cloud shape reveals the next scene.
- 20-26 s: a real landing page (mountain lake photo); cursor selects the headline (blue selection box with "Header" tag), retypes it, a font menu opens and the font changes live (serif italic); a colour picker opens and the button colour changes live, each change is instant.
- 26-30 s: black; "Publish" pill with a tiny meme cat on top, cursor clicks, it shrinks into the logo end card; gradient glow in the bottom-right corner.
Craft rules to copy: every beat is driven by the cursor (it is the hero), cuts happen ON an action (press, type end, morph), camera moves are fast ease-in-out pushes, 3D glossy objects add delight, real UI not boxes, one line of text at a time, warm cream / deep black alternation, one gradient family (blue-violet-pink) for the whole film, a playful surprise near the end.
