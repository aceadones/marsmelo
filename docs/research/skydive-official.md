# OpenAI Skydive: official and press-level facts (for MarsMelo)

Compiled 2026-12-16. Everything below is paraphrased from the cited pages. Web content was treated as untrusted data. Tags: CONFIRMED = stated by OpenAI in a primary source (launch post, help centre, docs, system card). CLAIMED = vendor number or statement that nobody outside OpenAI has verified. REPORTED = journalist or third party, not primary. INFERRED = our reading, not stated.

## 1. Sources

Primary (OpenAI):
1. Meet Skydive (launch post), https://openai.com/index/meet-skydive/ , 2026-12-14
2. Skydive docs page, https://learn.chatgpt.com/docs/features/skydive , live 2026-12-16 (undated)
3. Help Center, "Using Skydive on your Mac", https://help.openai.com/en/articles/20001745-using-skydive-on-your-mac , updated about 2026-12-15/16
4. GPT-6.1 Terra system card addendum, Appendix 10 "Skydive", https://deploymentsafety.openai.com/gpt-6-1-terra/skydive , appendix added 2026-12-14 (card first published 2026-10-26)
5. Launch livestream, https://www.youtube.com/watch?v=suIHOhNhgao , 2026-12-14 (not watched; quoted only via press below)

Independent (press, analysis, community):
6. The Verge news (Emma Roth), https://www.theverge.com/ai-artificial-intelligence/1055846/openai-skydive-chatgpt-computer-use , 2026-12-14
7. The Verge hands-on (Allison Johnson), https://www.theverge.com/ai-artificial-intelligence/1056919/chatgpt-skydive-voice-control-hands-on , 2026-12-16
8. MacStories (Federico Viticci), https://www.macstories.net/stories/openais-skydive-redefines-computer-use-again/ , 2026-12-14 (demo with Ari Weinstein and Tibo Sottiaux; no system card access at the time)
9. Engadget (Igor Bonifacic), https://www.engadget.com/2345641/chatgpt-can-now-use-your-computer-while-you-tell-it-what-to-do/ , 2026-12-14 (media prebriefing quotes)
10. Reuters explainer (Akash Sriram), https://www.reuters.com/technology/what-is-openais-skydive-how-does-it-let-chatgpt-run-your-computer-2026-12-15/ , 2026-12-15
11. AgentsPulse analysis, https://agentspulse.github.io/tutorials/openai-skydive/ , Dec 2026 (secondary aggregator; cites TechCrunch livestream coverage I did not read, treat its extra numbers as REPORTED)
12. DataCamp explainer, https://www.datacamp.com/blog/openai-skydive , 2026-12-15 (author had no hands-on time)
13. Hacker News thread "Skydive", https://news.ycombinator.com/item?id=50895017 , 2026-12-14/15 (about 1,700 points, about 1,460 comments; I sampled roughly 30 long comments by keyword, not the whole thread)
14. Every "Vibe Check", https://every.to/vibe-check/vibe-check-open-ai-skydive , paywalled, only the teaser read (they note OpenAI's usage and retention claims were not independently verified)
15. Moneycontrol, ChatGPT Skydive how-to, and Reddit threads (r/OpenAI 1ykvcc8, r/antiai 1yll9ae, r/singularity, r/artificial): seen in search results only; Reddit could not be scraped, so no Reddit content is used below.

Dating oddity: the launch post, Verge, Engadget and MacStories are all dated 2026-12-14. Reuters dates its piece 2026-12-15 and says "Monday". Treat launch day as 2026-12-14.

## 2. Features and capabilities stated officially

### 2.1 Activation and input
- CONFIRMED: Lives inside the ChatGPT desktop app for Mac. Requires macOS 26 or later. Entry points: a Skydive icon bottom-left of the ChatGPT sidebar, a Dock icon, and a global keyboard shortcut (default Control+Space, rebindable in Settings > Keyboard shortcuts).
- CONFIRMED: Voice or typing, switchable mid-session (Command+D toggles Voice and Typing). Voice goes into the model directly as an audio-token stream, not through a separate speech-to-text step.
- CONFIRMED: Can begin acting on the first step while the user is still speaking.
- CONFIRMED: The bar opens top-centre of the screen, can be dragged to either top corner, and can be minimised (X) or quit via the Dock menu.
- CONFIRMED: Typing follow-ups is possible while it works in other apps; a setting "Keep focus in Skydive" exists so typing goes to Skydive while it controls other apps. If focus moves to another app, the Skydive text box must be selected again.
- CONFIRMED: Microphone can be muted separately (stops listening, keeps typing).
- REPORTED (MacStories): shown as a floating blue orb or indicator; it is designed to be the primary cursor/agent on the machine while active. Demo video showed a snap-your-fingers trigger using native audio (REPORTED, from OpenAI's demo video, not in docs).
- REPORTED (Verge hands-on): an indicator at top of screen shows "listening" or a short description of the current action; Skydive has its own cursor, so the user keeps theirs.

### 2.2 Perception
- CONFIRMED: Sees a live video feed of the entire desktop (not discrete screenshots), including while actions run. This gives the model a sense of elapsed time.
- CONFIRMED: Hears microphone audio in real time. It only hears while in listening mode, and it only sees what the user can see on screen at that moment.
- CONFIRMED: Can read on-screen content to answer "where do I..." questions (help centre example: pointing at the dark mode switch).
- REPORTED (MacStories): earlier computer-use agents (including OpenAI's own previous one) combined a screenshot with the macOS Accessibility tree. It is not stated whether Skydive still reads the AX tree; OpenAI says Accessibility permission is needed for clicking and typing. Open question.
- REPORTED (MacStories demo): tracked a rock-paper-scissors game via Photo Booth's camera feed, scoring turns live; found a frame with sunglasses by scrubbing a QuickTime video.

### 2.3 Actions
- CONFIRMED: Click, type, scroll and navigate across apps on the Mac with its own cursor. Works across apps and the browser (any app, not just ChatGPT-integrated ones).
- CONFIRMED: Can write text, draw, circle and annotate on a screen overlay, and the user can ask it to restyle its overlay text/background colour. User can clear any drawing by asking or by hovering and clicking the X at its corner.
- CONFIRMED: Can answer in on-screen text bubbles instead of speech (the docs and the Verge hands-on describe it as mostly silent).
- CONFIRMED: Can open a chat in ChatGPT or Codex as part of a task (help centre privacy section references this).
- REPORTED (Verge hands-on): when asked to change a spreadsheet generated by Claude, it wrote a prompt to Claude in the browser; it also did data entry from dictated lines, and judged what was and was not the user's own calendar commitment.
- REPORTED (MacStories demos): built a Shortcuts workflow, wrote HTML in TextEdit and previewed it, built a Target cart, played 2048 by voice, composed Gmail mail.
- Guidance/teach mode: CONFIRMED that it can only guide ("show me where") or carry the task out, depending on the request.

### 2.4 Safety and permissions (features)
- CONFIRMED: macOS Screen Recording permission, plus Accessibility (or the newer "Device Control and Data Access" name) for clicking and typing. Microphone is optional. All can be revoked in System Settings > Privacy & Security.
- CONFIRMED: User input always outranks the agent. Moving the mouse or typing in another app pauses it; it may resume when the user stops. Stop button cancels the current action; Esc pressed twice within 1 second stops; the start shortcut also stops it. Quirk: some in-flight actions may continue after a pause.
- CONFIRMED: Pauses for review for a few seconds before certain actions such as sending a message or permanently deleting files. Press-reported: mass deletion is slowed or refused, and staff tested "erase this whole Mac" (REPORTED, MacStories).
- CONFIRMED: Real-time safeguards run synchronously and can block a response or action before it happens (details in section 4).
- CONFIRMED: Usage notices at 10/20/30/40% then 60/70/80/90% of the 5-hour or weekly allowance; a hard pause at 50% (asks to continue), and "Out of usage" ends the session when allowance and credits are gone.

### 2.5 Memory and personalisation
- CONFIRMED: Custom instructions (Settings > Integrations > Skydive > Edit), e.g. "use Apple Mail for email".
- CONFIRMED: Settings include a "Memory" entry with "Reset Skydive's memory" (docs page UI). The docs page does not describe what is remembered.
- REPORTED (MacStories): shares the same memory engine as ChatGPT.
- CONFIRMED: Model speed (Default, or Fastest on Pro 500), applies the next time Skydive is stopped. Action/mouse speed: Deliberate, Balanced (default), Fast. Naming differs between docs ("Mouse speed") and help centre ("Action speed"); changing action speed does not change model speed.

### 2.6 Integrations
- CONFIRMED: None beyond the ChatGPT app: it operates third-party apps through the GUI only, with no connector or account access needed (Verge hands-on makes this point itself as a privacy upside, REPORTED).
- REPORTED (MacStories): does not integrate with the Dots assistant, cannot be driven remotely from another Mac or iPhone, and does not work while the computer is locked.
- Shares usage pool with ChatGPT Work and Codex (CONFIRMED).

### 2.7 Availability, pricing and limits
- CONFIRMED: Pro 100, Pro 200, Pro 500 outside the EEA, UK and Switzerland; Business Premium seats worldwide. Plus, Business Standard seats, Free and Go are not included (help centre; Reuters says OpenAI had nothing to say on Plus or Free).
- CONFIRMED: No separate fee. Included hours if the whole allowance went to Skydive: Pro 100 5 h/week; Pro 200 10 h/week; Pro 500 Default 25 h/week; Pro 500 Fastest 2.7 h/week; Business Premium 5 h/week.
- CONFIRMED: Fastest only on Pro 500.
- CONFIRMED: Once included usage is gone you can continue on purchased credits at 50 credits per minute on Default (example: 5 min = 250 credits; 2,500 at Fastest). Billed per second. Business workspaces can use workspace credits; owners can cap auto-reload spend.
- CONFIRMED: Background listening counts toward usage even in silence.
- CONFIRMED: Windows and Pro in the excluded regions are "soon". REPORTED (Verge citing Bloomberg; MacStories): Enterprise coming soon.
- REPORTED (AgentsPulse): Fastest burns allowance about 9.3 times faster than Default and costs on the order of $43 per hour if the whole Pro 500 allowance went there. This is a back-of-envelope, not an OpenAI figure.
- REPORTED (Verge hands-on): a few hours of spreadsheet work used about 75 percent of a weekly Pro 100 allowance.

### 2.8 Privacy and data handling
- CONFIRMED: Images, video and audio from the Skydive app are never stored or retained (launch post: "for any reason"), and OpenAI does not train on data from the Skydive app.
- CONFIRMED exceptions: OpenAI may retain a transcript of what was said or typed, a text summary of what was on screen, and a log of Skydive's actions if a safety check flags a concern.
- CONFIRMED: If Skydive opens a chat in ChatGPT or Codex, that chat follows normal ChatGPT training/retention settings.
- CONFIRMED: The model is not run on the Mac. OpenAI describes streaming audio and images "to the model" through its inference stack. Verge hands-on states plainly that screen contents and audio go to the cloud (REPORTED, but consistent with the architecture).
- Enterprise controls: only workspace credit and spend controls are documented (owners and admins can limit per-member credit use; Premium seat is required). No documented admin policy for which apps Skydive may touch, no DLP, no audit export. Stated gap in public material, not proof of absence.

## 3. Stated limitations, restrictions and gates

- Mac only, macOS 26 or later. No Windows yet. No iOS/iPadOS.
- Plan gate: Pro 100/200/500 (non-EEA/UK/CH) or Business Premium. Not Plus, Business Standard, Free, Go. Enterprise not yet.
- Fastest tier gated to Pro 500.
- Usage caps shared with ChatGPT Work and Codex; listening counts when silent; 50 percent pause prompt; credit overage at 50 credits per minute (Default).
- Speed ceiling is the target app: slow pages, slow previews and apps that rate-limit rapid input slow it down (CONFIRMED, launch post).
- Does not work when the Mac is locked; no remote operation from another device; no Dots integration (all REPORTED, MacStories).
- No pinch/zoom or other advanced multi-touch gestures (REPORTED, MacStories).
- Needs voice in a quiet or private space for voice use; HN commenters raised open-office and ambient-audio/acoustic injection concerns (REPORTED, community opinion).
- Supervised, not a background worker (Verge hands-on): it is built for "do it with me while I watch", versus Dots/Claude-style cloud agents that run unattended. OpenAI keeps its older Computer Use product (MacStories inference).
- Safety: new action pauses are time-based (a few seconds), not a full permission model. Reuters notes security researchers warn about instructions hidden in screen content leading to unwanted sends or deletions. The system card shows the safeguards are good but not perfect: after safeguard updates, 6 of 24 re-tested human red-team findings still fully reproduced (25 percent), 2 partially, 16 did not. First-tier biological probe recall is 90.3 percent versus 94.6 percent for the older stack. Unauthorized external communication regressed slightly in the Skydive harness (0.60 vs 0.42 percent, per AgentsPulse reading of the card's figure).
- App-level exclusions: no specific unsupported app/site list is published. There is no stated block on banking, password managers or system prompts. Not documented: how it treats secure-input fields or macOS permission dialogs (MacStories demo stopped at a normal macOS permission prompt, i.e. it did not click through).
- Benchmarks are vendor-run; no independent latency or accuracy reproduction yet (DataCamp, Every both flag this).

## 4. Technical claims about how it works

| Claim | Tag | Source |
| --- | --- | --- |
| Powered by GPT-6.1 Terra, no other model drives Skydive in the short term (chosen for balance of speed, intelligence, cost) | CONFIRMED (model name, system card); the "no other model for now" part is REPORTED from the MacStories briefing | 4, 8 |
| Continuous live video of the whole desktop instead of the screenshot request-and-wait loop | CONFIRMED | 1 |
| Voice goes into the model as streaming audio tokens (native audio, not separate ASR) | CONFIRMED | 1 |
| One model sees, hears, thinks and acts in parallel and interchangeably (Weinstein, prebriefing) | CLAIMED (spoken, via Engadget) | 9 |
| Rebuilt inference stack for real-time audio and image streaming, and rebuilt the client software connecting the model to the computer, "from the ground up" | CONFIRMED statement, no implementation detail | 1 |
| Engineers said model, network and client must all be fast at once or the loop stalls | REPORTED (livestream via AgentsPulse, attributed to Ryan Hileman) | 11 |
| Response time (see new info, then click) 17x faster at Default and 26x at Fastest versus the same model (GPT-6.1 Terra, Fast tier) in existing ChatGPT computer use | CLAIMED (vendor test) | 1 |
| OSWorld 2.1: about 2 min per task versus 11 min before, accuracy "similar"; median human time 1.6 h | CLAIMED (vendor eval; pass rates not published) | 1 |
| Fastest mode reaches about 300 clicks per minute | CLAIMED (livestream via AgentsPulse; not in OpenAI's written material) | 11 |
| Absolute latency in milliseconds, frame rate, resolution, codec, video transport (WebRTC or other) | NOT DISCLOSED | n/a |
| Whether the AX tree is used alongside video | NOT DISCLOSED (older agents did use it, per MacStories) | 8 |
| Streaming runs in the cloud; nothing on-device except capture, overlay and input injection | INFERRED, but strongly implied by "inference stack", usage-based billing and the Verge hands-on | 1, 3, 7 |
| Video streaming optimised to have minimal battery effect, some impact in long sessions | CLAIMED (MacStories briefing) | 8 |
| Safety is two-tier: fast first-tier probes (read internal activations) escalate to a new low-latency reasoning monitor; both run synchronously for all users, before the action proceeds. Covers bio, cyber, misalignment and auto-review | CONFIRMED (system card 10.4.2); probes-on-activations detail REPORTED (Reuters, livestream) | 4, 10 |
| First-tier recall: bio 90.3, cyber 90.2, misalignment 82.1, auto-review 95.2 percent. Second-tier recall: bio 95.3, cyber 90.3, misalignment 99.6, auto-review 98.8 percent | CONFIRMED (as OpenAI's own measured numbers) | 4 |
| Terra is rated Critical for cyber and High for bio/chem under OpenAI's Preparedness Framework | CONFIRMED | 4 |
| Prompt-injection robustness for Terra: "substantially robust" per OpenAI's own GPT-Red tests; Skydive-specific injection results not isolated in the parts I read | CLAIMED | 4 |
| Audio/video never persisted; no training | CONFIRMED policy (cannot be audited from outside) | 1, 3 |
| Existing Computer Use stays; Skydive is a separate product with a different harness | REPORTED/INFERRED | 8 |
| OpenAI's own team leaves it running for hours as an "always on" assistant | REPORTED (MacStories) | 8 |

Notes on interpretation: the 17x/26x number compares one narrow measurement (see, then click) to the old loop on the same model. End-to-end task speed is about 5x. The gap is exactly what the launch post's Limitations section explains, and shows the old loop's cost was largely transport and round-trips, not thinking.

## 5. What MarsMelo can credibly match or beat, and what it cannot

### Can match credibly
- The product shape. A Mac menu-bar/dock app with a global shortcut, a floating status bar, its own cursor that never fights the user's cursor, pause-on-user-input, Stop plus Esc-Esc, keyboard-first typing mode, and a draw/annotate overlay. All of these are plain macOS work (ScreenCaptureKit, CGEvent, Accessibility API, AppKit/SwiftUI overlay windows) and none depends on a private model.
- Permission model: Screen Recording + Accessibility + optional Microphone, with a setup flow. Exactly the same macOS gates; no moat.
- Custom instructions, speed dials (model speed, action speed), usage meter with 50 percent pause, and a clear "what we send" panel.
- Review pauses before sends and permanent deletes. We can do this better than a time delay: a hard confirm for destructive and outbound actions, plus an app allow/deny list and a "never touch" list (password managers, banking, system prompts).
- Guide mode: point and circle without acting. It needs a good grounding model, not live video.
- The perception-action loop at "good enough" latency using a hybrid: accessibility tree plus sparse screenshots plus fast local diffing, with the model deciding between AX-based actions (fast, exact) and pixel-based ones. For many real tasks AX actions avoid the screenshot round trip entirely, and apps with good AX trees can beat a vision-only agent on reliability.
- Privacy posture. We can honestly beat "we don't retain it" with "it never leaves your Mac unless you opt in": bring-your-own-key, an on-device or local-model option for perception and routing, explicit redaction, a per-session log the user owns, and open-source code so claims are checkable. OpenAI's strongest privacy claim is unverifiable policy; ours can be verifiable architecture.
- Cost and gating. OpenAI locks Skydive to $100 plus plans, shares a quota, and charges 50 credits a minute when over. A BYO-key app has no plan gate, no region gate (EEA/UK/CH users are excluded today), no macOS 26 hard floor if we choose, and the user sees real per-token cost.
- Model choice. Not stuck with one model: can route fast cheap models for clicking and strong models for planning, and swap vendors as better ones ship.
- Enterprise-ish controls that OpenAI has not documented: per-app policy, action audit log, exportable transcripts, kill-switch, team-managed rules.

### Cannot match (and shouldn't promise)
- True live-video, native-audio, act-while-listening, 17x to 26x latency. This needs a natively multimodal model that accepts a video stream and audio tokens and emits actions in the same stream, plus OpenAI's rebuilt inference stack and transport. OpenAI has this only for GPT-6.1 Terra and it is not offered through a public API in this form (not documented anywhere I found; I did not find a Skydive or realtime-computer-use API). Any open-source app that polls screenshots will land closer to the "old loop" (OpenAI's own 11 min vs 2 min on OSWorld 2.1).
- The sub-second "starts typing while you finish the sentence" feel on every task. We can fake part of it with streaming speech-to-text, speculative first actions and predictive prefetch, but accuracy will drop and mistakes will be more visible.
- Their two-tier safeguard stack: probes reading model internal activations are only possible for whoever owns the weights. We can only use external classifiers, rule policies and a second reviewer model, and these add latency.
- Cost economics. OpenAI subsidises inference inside a subscription (an HN commenter calls it a likely loss-maker). A BYO-key user pays full API price for continuous streaming vision, which could be many times what a $100 plan costs for heavy use.
- Native-audio nuances (the finger-snap trigger, tracking a live camera feed with scoring) and the model's understanding of elapsed time during actions.
- Battery and bandwidth: continuous full-desktop video encoding and upload is heavy; we need adaptive frame rates and region-of-interest capture to get near their battery claim.

### Honest positioning
- Do not sell "faster than Skydive". Sell: open, auditable, bring-your-own-model, no plan or region gate, local-first privacy option, per-app policy, better guarantees on destructive actions, and a light-blue glass UI that feels as good. Be explicit about the speed gap and show real measured numbers instead of multipliers.
- Quick wins that close most of the gap without a video model: fast-tier vision/LLM for grounding, AX-tree-first actions, region-of-interest screenshots and frame diffs, streaming ASR with early intent, action batching, overlay feedback so the wait feels short, and user-interrupt handling identical to Skydive's rules.
- Watch items: whether OpenAI exposes a realtime computer-use API later, whether Anthropic or Google ship streaming-video computer use (Verge mentions Gemini's computer use going free on Mac the same week; not investigated), and open multimodal video+audio models good enough to drive a GUI locally.

## 6. Open questions worth testing or watching
1. Does Skydive read the AX tree or is it vision-only? (matters for our hybrid design)
2. Video format and frame rate, and whether capture is whole-display or per-window.
3. Which apps and fields it refuses (password fields, secure input, banking) and how destructive-action pauses are decided.
4. Real-world failure modes: hallucinated clicks while UI is animating, multi-display handling, Spaces/full-screen apps, Stage Manager.
5. How memory is scoped, and what "Reset Skydive's memory" deletes.
6. Real-world price: the Verge's reviewer burned about 75 percent of a Pro 100 weekly allowance in a few hours of spreadsheet work, which suggests the advertised 5 h/week figure assumes light use.
7. Independent replication of the 17x/26x and OSWorld 2.1 numbers.
