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
