# Story Memory in Novelist

Story Memory gives the author and assistant the evidence they need for a particular writing task, point in the novel and route. It combines the linear and Twine-style workflows in **Novel Writing Memory Strategy**. Use the current scene, the author's rules and a bounded selection of relevant evidence. Each selected fact, summary and style example has an inspectable source. The manuscript and author-approved records establish canon.

## Author workflow

Open **Story Memory** from Novelist. Use **Plan** for the author's rules, scene objectives and open threads, **Research** for evidence and state, and **Review** for memory proposals and revision impact. Reuse the scene inspector and source navigation. A free Markdown project can start with selected files or a passage and enable the deeper story tools when it has scenes to organize.

From a scene, select **Prepare story context**. Choose the task, scene or passage, viewpoint and, for branching stories, a saved/current route or a shared passage with several possible incoming states. The preview shows what will be sent, the scope and provider/model, the budget by section, missing evidence and the reason an item was selected. Expand or remove optional items and open their sources. A required item that exceeds the budget prompts a narrower selection or different model. Send starts the reviewed task from that exact context.

After editing, choose **Review memory changes** on a saved scene. Inspect the proposed events, knowledge, continuity conflicts, thread changes and style candidates alongside the quoted evidence. Approve, edit, dismiss or defer items. Undo or compare an approved memory change in **Review**, and follow affected items to the original draft or later scenes. Keep unpublished story states private to the project.

## What the stack retains

| Layer | Records and use |
|---|---|
| Author's rules | A short, approved brief with perspective, tense, intended experience, pacing, dialogue, exposition and stylistic boundaries. Include applicable rules in every author writing task. Keep `style.md` editable and preserve its existing read path. |
| Novel and manuscript | Premise, themes, narrative direction and hierarchical synopsis, act, chapter and scene summaries. A summary references the original passages and revisions used to make it. Drill down to the original prose. Higher summaries refresh from eligible original evidence. |
| Characters and world | Stable identities, locations, objects, groups and world rules. Derive evolving physical, social, emotional and psychological state, relationships, motivations and character arcs at the requested point. Keep narrative and dialogue voices available by narrator and character. |
| Temporal canon and knowledge | Sourced events and facts with validity boundaries and reveal rules. Distinguish world truth, a character's knowledge, belief or suspicion, reader disclosures, narrator permissions and private author plans. Keep story chronology separate from the order of disclosure. |
| Style and examples | Consume the approved [Writer Style profile](novelist-writer-style.md). Add a separate library of short, explicitly approved prose examples anchored to their source revision and tagged by POV, narrator, character, scene type, tone, purpose and cadence. Retrieve a few applicable examples within budget. Require separate approval for an AI-assisted passage to join that library. |
| Episodes and working material | Retrieve prior encounters, decisions, passages, motifs and other evidence when relevant. Include the current scene and the author-selected editor excerpt in the current task. An unsaved selection is transient context attached to its observed revision. |
| Editorial intent and feedback | Keep author decisions, revision-anchored feedback, suggestions, hypotheses and counterfactual ideas with their disposition and provenance. Track open threads, promises and foreshadowing with introduced, last-seen and intended payoff points, dependencies, audience, and deliberately dormant or resolved states. |

Use project and story identity plus manuscript/graph revision to scope all records. Source references carry stable scene or artifact ID, source revision and an exact passage or event reference. Alternate drafts start with an explicit fork of the selected state, then resolve and write within their own scope. Store approvals and rejections separately from prose generation. An AI contribution becomes authoritative only after an author approves it, and an author may establish a rule or plan directly without inventing a scene citation. Rules, events and knowledge retain their individual provenance.

## Branches, state and disclosure

Extend the existing story graph and route replay to support typed conditions and effects over a baseline state. Use flags, bounded numbers, enumerated relationships and sets such as inventory. Validate types, references and bounds before applying a transition. Record events once. Reconstruct a route from its ordered scene visits, stable choices and approved events. A linear novel uses ordered scene positions in the same model. Preserve existing route checkpoints by resolving their old source/choice/target identity where it is unambiguous. Surface obsolete or ambiguous checkpoints as review items. Keep authored chapter order as the linear publication order.

Represent global canon, conditional canon, branch facts, passage-local facts and actual path history explicitly. Keep counterfactual paths in a separate author scope. Apply scene and choice effects in the same deterministic order in planning, preview, replay and export. Back and resume reproduce the visited prefix and its state. Two routes can arrive at the same scene with equal inventory and different past interactions, emotional state or reader experience. Retain the relevant event history for those distinctions. Record visits, offered and chosen actions, introduced people and places, revelations, repeated beats and motifs. Track reader disclosures separately from each character's state, including under a POV change or a loop.

Attach a **passage contract** to a scene when useful. Include entry requirements, optional conditions, POV, scene objectives, tone, prohibited reveals, required outcomes and outgoing choices. At a merge, show what holds across the incoming states, what is conditional, and what is incompatible. A context for a shared passage receives common facts and the relevant guarded differences. A context for a chosen route receives evidence for that route. Keep the author-only comparison separate from the reader or character view. Let the author preview and approve complete renderings of conditional prose in representative states, including transitions around optional fragments.

Reuse the existing graph for trees, foldbacks and hubs. Add host-validated conditions for state-driven passages and eligible storylets, with deterministic selection or explicit reader choice. Record each important choice's immediate, delayed, emotional and thematic consequences and intended payoff. Use bounded state exploration and reuse equivalent work when the scene, relevant variables and relevant history agree. Report witness routes and incomplete coverage. A limited search never establishes that a constraint always holds. [Story graph and typed rules](../crates/qt-novel/src/structure.rs) · [Route replay](../crates/qt-novel/src/reader/routes.rs) · [Continuity projections](../crates/qt-novel/src/story/continuity.rs)

### Review a passage from one viewpoint

Choose **Continuity** in Story Memory, select **Character** or **Narrator**, and enter the viewpoint. Select **Disclosed facts** after choosing the name if you want eligible knowledge included. Changing the name resets that choice. The working passage always remains visible to the model, including any secrets written there. Automatic author rules, Writer Style, earlier passage search, summaries, examples and source expansion are unavailable for a named viewpoint.

Review the exact request before sending. **Show in draft** selects the matching text for a unique citation. Continuity, Style and Pacing require exact quotations from the working passage. Supporting quotations must match a disclosed section in the same reviewed request. An ambiguous quotation offers no automatic jump. The response does not edit the manuscript or approve a fact.

### Keep a private change on one path

In a branching manuscript, open **Reader preview → Reader memory · author → Load path memory**. Choose **Record a change**, give the property and its new value, then quote unique words from this visit. **Stage change** saves a proposal. Check the quotation, visit number, story day and any earlier change it follows before choosing **Approve change**. **Dismiss** declines a proposal. **Withdraw approval** retains its history and invalidates later changes that relied on it.

The change takes effect at this arrival on this path. Back, resuming a route or repeating a scene updates which approvals apply. A flashback shows values effective on its own story day. A revision to the route rules or rendered evidence can invalidate an approval even if the quoted words remain. Restart preview after editing.

Under **Compare paths · author → Story Memory · reader**, pick a checkpoint at the same scene. Approvals from before branching appear separately. The path comparison distinguishes one shared approval, two independent approvals with equal values, conflicting values and changes seen on just one path. This private review never inserts those values in prompts or reader exports. For a character’s knowledge use **Route fact** instead.

### Passage-local observations and route comparisons

In **Reader preview → Route fact**, choose **Only in this passage** to limit a fact to the current rendering. Reader and character disclosures happen here. Leaving clears that observation. Back or a later visit evaluates the discovery conditions and rendered evidence again. Ordinary route facts retain their disclosure history. Passage-local claims never become earlier-visit context for drafting.

**Compare paths → Discovery across all paths** is an author report. For a fact marked **Sometimes**, follow the known and unknown routes from the entry. Each number identifies the original choice position, starting at one. The report considers loops and distinct disclosure histories even where inventory is identical. It shares one million work units and 64 KiB of route evidence across claims. A search may hold 100,000 states and each witness is limited to 256 steps and 4 KiB. The report stops at 256 KiB and labels incomplete results. Notebook projections allow up to 4 MiB, 4,096 notes and two million note–visit pairs. Ordinary viewpoint text excludes counterfactual routes.

### Reader inventory

A discovery can represent an item. For example, grant `key` on **Search the cabin**. Require `key` on **Unlock the door** and remove it when the reader hands it back. In **Manuscript tools → Branches → Reader inventory**, choose the discovery, enter **Brass key** and choose **Save item**. Select an existing name to edit it. **Remove item** removes the public label and keeps the story rules. **Undo branch edit** restores the previous graph.

Reader shows **Carrying** only while a named item is held. Back and resume reconstruct possession by replaying the path. A relevant item rename changes the checkpoint's rule revision. Compare paths distinguishes items held on each arrival. Playtests show pickups and losses at the affected visits. Repeated grants do not increase a quantity. The item belongs to the reader's current path. Character possessions, counts and transfers need additional state.

Use public names. Standalone HTML and reader packages contain every item label in their data, even though the reader sees only the current inventory. Static Twee export refuses this feature. A manuscript or route exported for reading as Markdown contains prose only.

The graph stores up to 128 explicit discovery-to-name pairs in `qt_public_inventory_v1`. Names are distinct ignoring case and limited to 80 characters. An existing extension field named `inventory_items` does not opt into publication. The reader package exposes the approved mapping as `inventory_items` in schema 5. Books without item names retain the older schema and revision representation.

Passage contracts take the discovery ID, such as `key`. A failed check shows the item name and ID, the pickup visit and any loss or later pickup. It describes authored rules. Check what each character actually carries against the prose.

### Offer an optional scene from several places

In **Manuscript tools → Branches**, load an existing graph and expand **Offer a storylet**. Pick an optional scene, give the reader a choice such as **Visit the lighthouse**, then tick the scenes where it should appear. If the reader needs a discovery first, select it under **Required discovery**. **Review starting scenes** lists the selected locations. Choose **Add storylet** to append the choices in one edit. **Undo branch edit** removes that batch.

By default, selecting the offer in one place hides it everywhere else on this path. Going Back to before that decision restores it. Visiting the same scene through an unrelated choice does not consume the offer. Turn on **Offer again after selection** for repeatable choices. Plan a way out of the scene yourself. QT never inserts a return link.

Each starting scene gets an ordinary editable choice. Later changes apply to that choice alone. The shared once-only rule grants and checks a generated public discovery ID. Reader packages and standalone HTML include this ID and all authored rules. Keep private notes out of reader labels. Guarded offers are unsupported in static Twee. Native Harlowe and SugarCube projects retain their own source and runtime behavior.

### Counters on choices

In **Branches**, edit a choice, expand **Availability and consequences** and choose **Add counter**. For a **Collect** choice, call the counter `coins` and keep **Add 1**. On a **Spend** choice, use the same name, set **Offer from** to 2 and **Add** to −2. The reader must collect twice to spend. **Set** replaces the value and **Check only** tests a range without changing it.

Each counter starts at zero. Both endpoints of the offer range count. QT hides a choice if the result would fall outside 0–9999. One choice can use one counter, and the graph can contain 128 distinct counter names. Back and resume replay the choices. Inspect **Visit history** for changes and **Compare paths** for differences. Numbers govern choices independently of inventory labels, passage contracts and prose variants.

Counter rules are public in schema 6 reader packages and standalone HTML. A story without them continues to use the earlier package schemas. When an older save has no rule revisions and its path now crosses a counter, QT asks you to replay that path. It leaves the original save intact. Static Twee export reports unsupported rules. This feature does not change native Twine story formats.

### Check scene arrivals

In **Reader preview → Playtests · author**, choose **Run playtests** and expand **Scene arrivals**. Read the route under **How to reach it**. The [Detour example](workspace-examples/reader-arrival-audit.png) reaches Landing without the required Brass key. Picking it up in Landing is too late for the entry rule.

This check follows reachable choices beyond the three sample runs. It examines the last step separately even when two paths produce the same state after entry. It lists failed passage rules, blocked stops, selected alternate passages and possible flashbacks. A change of day can be intentional. A representative path does not establish what a character knows. Private ledger decisions need their own explicit comparison.

QT reports incomplete searches separately from omitted examples. Navigation coverage can still be available when the additional passage and inventory state exceeds the arrival check's budget. The report keeps at most 512 examples and 1 MiB of output. The run does not edit the book or send a model request.

### Check a character’s feelings across scenes

Open a scene in **Reader preview**, expand **Passage contract · author**, and choose **Load passage contract → Character feelings → Add character**. In the opening scene you might leave Ada feeling calm. At a later scene, enter the feeling you expect Ada to have on arrival and optionally the feeling she leaves with. Choose **Save and check**.

Use consistent names and wording. QT checks exact authored values, even when the point of view changes. An empty entry skips the expectation. An empty exit carries the prior feeling forward. The report distinguishes a missing earlier note from a different feeling and identifies the visit that supplied it. Treat a difference as an invitation to check the transition in the prose.

These expectations live in private passage contracts. They never change reader choices or supply facts to a model. Inspect a specific path, compare arrivals or inspect the visits reached by a sample playtest. The merged **Scene arrivals** search does not check character feelings, and a stopped playthrough cannot tell you what happens on a later loop.

### Find a motif in a playthrough

After **Run playtests**, choose **First**, **Last** or **Explore** and open **Find a motif**. Enter up to 128 characters and choose **Find phrase**. Step through occurrences with **Previous** and **Next**. **Inspect visit** shows the passage from that run. It leaves your reading route and checkpoint alone.

Matching is exact and case-sensitive, including Markdown punctuation. The results give one-based character positions in the rendered visit and a short excerpt. Only the first 512 non-overlapping matches are shown. Changing runs clears the search. This private search reads the saved playtest result, so run playtests again after edits. It does not send, export or save the phrase.

### Compare earlier Reader decisions after branching

If you saved Reader decisions while drafting a linear book, open **Reader preview → List routes**. Take a second path to the same scene as a saved route. Expand **Compare paths · author**, leave the character field blank and open **Story Memory · reader**. Choose **Check memory with** the saved route. The report groups identical approvals and shows the actual source and reveal visits on each path. Run it again after edits.

This comparison is private and read-only. QT checks Preview, Branches, Story bible and Story Context for the active package. It matches the rendered text and approval revisions, filters by the date of the current scene, and checks earlier decisions in the same chain. A reveal before the source or a necessary earlier disclosure needs another visit. Flashbacks can hide later developments. Changed evidence, a different passage rendering or an incomplete chain can leave a fact out. New branch-specific approvals are outside this comparison.

To reproduce the [Lantern example](workspace-examples/reader-ledger-comparison.png) with a local Linux build, run `/usr/bin/python3 sdk/check-novel-reader.py target/debug/qt target/lantern-check target/debug/qt-cli sdk/fixtures/lantern-route --case ledger` on a machine with Xvfb and OCR. The runner uses a disposable copy. Only the path through **Look** encounters the lantern. Neither path should disclose the author-only plan.

## Build a bounded context

1. Resolve and pin the task, project, source revisions, scene or visit, viewpoint, route or incoming state set, and package authority. Apply these scope and disclosure rules before authorizing any text for retrieval. For example, a chapter summary or style excerpt containing a later reveal is ineligible for an earlier viewpoint, even if a match ranks highly. Use an eligible source excerpt or a scoped summary in its place. The same decision applies to counts, snippets and source links in restricted views.
2. Assemble eligible candidates from exact and full-text search, optional scoped semantic similarity, entity and dependency traversal, temporal and route projections, metadata, style matching and the summary hierarchy. Start with the existing manuscript search and local full-text storage patterns. Keep semantic indexing in a project-specific, rebuildable index. When an embedding provider receives prose, have the author choose the provider and approve the source set before indexing. Ranking favors task relevance, authority, time, narrative importance and applicable style. Deduplicate sources and use compact references before expanding passages.
3. Budget against the selected model, including framing, tools if present, response and reasoning reserve. Count the assembled request where supported. Label a local estimate as such and enforce the configured input bound. Keep required instructions, authorized current prose and required scene constraints intact. Allocate the remaining space to state, threads, prior prose and style examples with task-specific caps. Show omissions in the author preview and require review of any expanded context before sending additional source material.
4. Expose typed read operations for state, character/reader knowledge, events and relationships, world rules, threads, previous interactions, style examples and eligible passage search. Scope every request to the same task, revision, viewpoint and remaining budget. Use these operations from the host preview and optional governed agent expansion. Revalidate the live package, revisions and provider/model at send and completion. A changed scope or provider requires a fresh preview. Use the existing isolated route-review pattern for scoped tasks. [Manuscript search](../crates/qt-novel/src/index.rs) · [Scoped route review](../crates/qt-app/src/manuscript/preview.rs)

Planning, drafting, continuity, style, pacing and memory curation use separate task roles with only their relevant layers and permissions. Brainstorming and outlining can use explicit author scope and return proposals. Drafting and line editing return reviewable prose. Reviewers produce sourced findings with the target revision. Curators propose memory changes. Use the same bounded task runner and prohibit cross-role context carryover by passing a fresh, scoped context to each role. Approval of a suggestion or edit does not automatically approve any derived canon or preference.

### Review a suggestion as memory

In a saved linear scene choose **Speakers & events**, preview the passage
and send it for review. **Keep** and **Dismiss** last only for that review.
**Review as memory** finishes the review and opens a [private proposal](workspace-examples/curate-draft.png)
for one uniquely cited suggestion. Enter a property and check the proposed
value, day, audience and reveal. The audience starts at **Author only**.

**Discard draft** leaves the ledger untouched. **Stage for review** writes
a pending item. [Approval](workspace-examples/curate-approved.png) is a
separate decision. Neither step sends another request or changes the scene.
If the saved scene changes, review its new wording before staging. Standalone
Markdown retains the temporary review without creating a manuscript.

The isolated `sdk/check-editorial-jump.py --extract --during revoke` check paused an approved loopback request after receipt and revoked the workbench before delivering a valid finding. The [open dock](workspace-examples/story-extraction-revoked.png) showed that Story Memory was unavailable. The reply was discarded. Neither the scene nor the manifest changed, no ledger was created and the provider received no second request.

### Decision-linked threads

On an isolated Linux desktop, the author followed Breakwater → Pier and
[linked the returning gulls](workspace-examples/thread-decision.png)
to Reader decision #1, “Tide = rising”, first revealed at Pier. Editing
the earlier source and restarting left the [thread historical](workspace-examples/thread-decision-stale.png).
The setup passage was unchanged. The [revision comparison](workspace-examples/thread-decision-impact.png)
showed both the original approval and the current evidence failure.
The thread, ledger, notebook, manifest and Pier hashes matched after
inspection. No provider request was made.

A thread can depend on one Reader decision at a time. Its link follows
the exact approval chain. A new approval cannot silently repair a historical plan.
Linear decisions are excluded from branching boards and private route
planning. Saved task checks are described below. Route-specific canon links remain open.

### Reconnecting library entries

Revising one entry preserves its position, kind, source scenes, explicit reveal and current decision links. An exact example may move to a different character range in the same saved scene. The host checks replacement decisions against the original approval history, including inherited reveal and day limits. Missing historical evidence prevents approval. A changed manuscript, source or library invalidates the pending replacement. A single locked write records the new entry and the previous approval with its replacement revision. Only current entries participate in retrieval and impact checks.

A Reader eligibility pass checks every source scene, reveal and decision for each entry before scheduling any file reads. A summary citing both a visible and a future scene contributes no reads. Entries that pass share a single read and digest per scene. Each example still has to match its own exact character range. Author inspection uses the full saved manuscript under its snapshot lock. Neither pass caches prose for the next request.

In an isolated Write session, extending Breakwater made both original entries stale. Cancelling the [summary comparison](workspace-examples/library-reconnect.png) preserved the original library bytes. Approving the revision saved “the ebb begins” at revision 3. The example remained excluded until the author selected the full saved passage and approved the [exact replacement](workspace-examples/library-example.png) at revision 4. Restart restored [both earlier approvals](workspace-examples/library-earlier.png). The [Pier request preview](workspace-examples/library-preview.png) included the two revised entries and omitted the old summary and shorter example as separate sources. No request was sent. The manuscript, scene files and notes retained their hashes.

The desktop check used source changes. Rust integration tests covered Reader approval ancestry and divergence, a changed source between review and approval, a competing write, Unicode ranges, subsequent source changes and snapshot recovery in both book layouts.

### Reconnecting a historical thread

The isolated Linux fixture paired a resolved beat at Pier with a
reapproved tide decision. [Review replacement](workspace-examples/thread-relink.png)
showed the old and new revisions of #1. Cancelling left the thread file
byte-identical. Confirming the link appended the replacement. The
[old resolution remained historical](workspace-examples/thread-beat-review.png)
until the author reviewed the passage and beat. After restart, the
[resolved thread and both revisions](workspace-examples/thread-reconnected.png)
were visible. A subsequent simulated undo in the fixture ledger followed
by Reload threads made the thread historical again.

The original plan, setup and beats were unchanged. Only the replacement
and confirmation were appended. The fixture ledger was restored and
the manuscript, notebook and ledger hashes matched. No provider was
contacted. A regression test also covers a later resolution outside the
setup visit, a new proposal number, a changed setup passage and a second
undo.

### Saved task previews

In an isolated Linux Write session, the author selected the cliff
checkpoint, searched for “gull” and added the incoming choice from the
first visit. The local record was 491 bytes with one numbered step.
After restart, choosing the same scope and search [rebuilt three
sections](workspace-examples/task-reopened.png), including “Climb” and
“The tide has turned.” The estimated input returned to 1,136.

Changing just the opening visit and preparing a new two-section preview
left the exact search result intact. [Reopening refused the stale
record](workspace-examples/task-reopen-stale.png) and preserved the
two-section preview. Restoring the source and disabling Novelist in
another process blocked reopening in the running window. No provider
requests occurred. After fixture restoration, the ten original file
hashes and the saved record matched.

The record is a local check for the active task. It cannot reconstruct
unsaved prose or restore different controls. Reopening checks source and
approval revisions, source spans, scope, model and budget before offering
the rebuilt request for fresh review. It cannot resume a live reader
instance or an embedding session. The project report below checks saved inputs across tasks.

### Check library evidence after an edit

Open **Story Memory → State changes → Load state changes → History** and choose **Compare saved state**. The first list shows recorded events between the chosen revisions. **Library evidence** checks the current saved manuscript. A source warning names each scene whose saved text or example range changed, or whose source or reveal is unavailable. A decision warning lists the affected decision numbers. A single entry can have both warnings. The report shows labels and scene names without copying private passages. Open the author library to review a replacement.

In [isolated Write](workspace-examples/story-library-impact.png), changing Breakwater flagged both an unlinked summary and an example while the Fog summary remained current. No model was contacted and comparison left the manuscript, library and ledger unchanged. Regression checks cover a missing source, restoring the original bytes, combined decision and source drift, and deduplication of missing references.

### Project input report

In an isolated Linux Write project with **Beach.md** and **Hill.md**,
the author saved Continue and Line edit previews respectively. The
initial scan reported two tasks with no disk changes. After an external
edit and a restart, the [project report](workspace-examples/task-project-impact.png)
flagged only Beach.md. Its link opened the changed file. The exact reopen
check rejected the revised passage. Restoring the file, rescanning and
[reopening the original task](workspace-examples/task-project-recovered.png)
cleared the warning. Both task records and both Markdown files matched
their original hashes. No provider request or `novel.json` was created.

This advisory scan compares files as encountered, outside the manuscript
lock. It includes shared metadata and earlier scenes that could become
new search matches. This can flag a task whose exact request still
rebuilds. Conversely, unchanged files alone do not establish that the
current selection, unsaved text, model or permissions still match.
[Scan limits and access](workbench-sdk.md#host-rendered-manuscript-contributions)
apply. Older records require individual review and a fresh save to join
the report.

### Why a source was included

Expand a section in [Story Memory](workspace-examples/context-inclusion.png)
to see why it was included. Reasons stay on the desktop. The exact provider
request shows the text and section labels separately.

In a linear manuscript the host checks disclosure before ordering candidates.
A substring in the text comes first, then a match in the approved label.
Within either group or among remaining sources, Style and Line edit prefer
approved examples, and Pacing prefers summaries. Other evidence follows in
order of state and facts, earlier passages, summaries and examples. The last
contributing scene breaks ties, with original order retained for equal ranks.
Route previews keep their visit order. Selected semantic results follow direct
evidence in similarity order. A changed request requires fresh review before
sending, including when a saved task rebuilds with a different order.

### Local token counts

The preview always shows a conservative input estimate, using one token per UTF-8 byte plus 512 for framing. It uses that estimate to choose which optional sources fit. A matching native llama chat model already in memory can also count the formatted request with its own tokenizer. This count includes the system message and the provider’s JSON wrapper. A count never starts generation, loads or replaces a model, or changes the generation cache. If the worker is busy for 100 ms, the estimate remains available. Remote providers receive no counting request.

The native output reserve follows the same model, generation and request limits used at dispatch. Both output and reasoning share it. Changing that limit, the active model or the evidence invalidates the review. The count does not authorize additional evidence. An oversized required passage can still fail the conservative check before tokenization.

On an [isolated Linux desktop](workspace-examples/story-local-token-count.png), `sdk/check-context-tokens.py --provider-cap` loaded SmolLM2 135M Q4_K_M. The 2,048-token window reserved 24 tokens and left 2,024 for input. The preview estimated 1,001 and measured 186. No requests reached loopback and neither scene nor the manifest changed. A second native test used a plain Markdown story containing “Café lights flickered.” The reviewed request and the actual stream both reported 186 tokens. A conversation override of 16,384 and a model declaration of 8,192 respected the configured native window of 2,048. A smaller override of 1,500 remained intact. Generation preserved the file and created no book metadata. The provider tests also checked cache position and prefix reuse. A separate loopback check verified the unchanged remote preview and reviewed request.

### Private World citations

Open a saved scene in a linear manuscript, then choose **Story Memory → Plan → World state**. Enable **Include private state** and preview. Expand **Private state** and choose **Preview cited words** to add the [exact approved quotation](workspace-examples/story-world-citation.png) to the local preview. **Remove from preview** drops it. Sending requires a separate review action.

Each link points to 1–700 Unicode characters in another scene from the current, approved World ledger projection. Longer references stay unexpanded. The source and ledger are rechecked on expansion, removal, saved-preview replay and send. Character, narrator and author plans gain no new source access. Existing reader and branch policies stay separate.

On private Linux, `sdk/check-context-reasons.py --world` opened the earlier quotation “Café lantern shines.” from Fog, removed it and restored it. One reviewed loopback POST included the quotation once. Both neighboring private markers were absent. Both drafts, the manifest and the ledger retained their exact original bytes. Rust checks also covered forged spans, oversized quotations, task and model changes, saved preview replay and stale state.

### Search earlier scenes by page

For a linear **Reader** task, enter a query and choose **Semantic search → Review search sources**. **Next page** and **Previous page** browse source text locally. Newer scenes come first. Within each scene, lines keep their original order. Each page contains up to 128 distinct nonempty lines of at most 1,024 bytes apiece. Only **Approve local search** submits that page and the query to the configured local embedding model. Switching pages clears the approval, results and selection.

The scan stops at 32 pages of results, 4,096 earlier scenes or 64 MiB of input, whichever comes first. One additional file of up to 8 MiB may be read to detect the byte limit. The preview checks every scanned revision again, including lines from earlier pages that affected deduplication. A page does not include future scenes or the working scene. An exact match can still appear separately from semantic results. **Preview selected passages** shows what would be added before the separate send action. Reader paths use their existing visit limits.

On isolated Linux, `sdk/check-context-pages.py` reviewed 128 lines, visited [page two](workspace-examples/story-search-page.png), returned to the first page and reopened the second. Only then did the author approve the local BGE small English Q8_0 search for “bird”. The single reviewed loopback request contained “A ferry crossed the quiet water.” and “Café: a lone gull.” as its only two sections. No query, earlier page, history or tools were included. The source files stayed unchanged.

### Related passages on reader paths

On the saved cliff path at The lantern, searching for “bird” with the local
BGE small English Q8_0 model showed [two eligible lines](workspace-examples/route-search-sources.png).
The harbour branch, current scene and ending were absent. The gull ranked
first. After selecting only that result, the isolated loopback provider
received [the working text and the gull line](workspace-examples/route-search-preview.png).
Neither the query nor the unchecked tide line appeared in the request.

The same search accepts a live arrival. Shared arrivals compare complete
renderings before line extraction, then omit visit numbers and choices.
Tests cover the shared embedding inputs, changed arrival order, expired
live visits, alternate prose, selection and draft protection on loops and
a second matching line outside the exact excerpt. Character and planning
scopes exclude semantic search. An active alternate still requires Reader
preview. Local ranking does not persist across restarts.

### Optional evidence check

An isolated Linux Write run used the saved cliff route and searched for
“gull”. Each explicit evidence check sent the same two sections and one
offer for the choice into visit 2. The check cost an estimated 1,215 input
tokens. A malformed reply left the original preview available. The next
[proposed change](workspace-examples/evidence-request.png) showed the
reason, “Climb”, the preceding visit’s ending, the local source and the
increase from 1,066 to 1,136 estimated tokens. **Keep original** restored
the two sections. After a third check, **Exact revised request** showed
the new three-section prompt. **Use expanded preview** made no request.
Only **Send reviewed context** sent “The tide has turned.” The loopback
server received three checks and one writing request, each with two
messages and no tools. All ten checked Markdown and JSON files matched
their original hashes after exit.

The optional check works only in a completed Reader preview. It can
request one incoming choice or eligible cited passage per check. Private
planning, character knowledge and unfinished semantic searches are
excluded. A passage can be exhausted or exceed the remaining budget at
resolution. In that case the author can continue from the original
preview, which is revalidated on send. The run used a scripted provider
and does not measure model judgment.

### Incoming reader events

The first event expansion follows the actual edge into an earlier visit.
A search for “gull” on the cliff route shows the cliff visit and its
outgoing choice. [Preview incoming choice](workspace-examples/incoming-choice.png)
adds “Climb” and “The tide has turned.” In the isolated desktop check the
estimate rose from 1,066 to 1,136. No request reached the loopback server
until the author sent the reviewed context. The request contained two
messages and three sections with no tools, checkpoint names, project
paths, unchosen options, private state or author notes. Prose, notebook,
structure, checkpoint and book files remained byte-identical.

This read is available for a single live or saved reader arrival.
Shared evidence has no single chronology. Character knowledge does
not authorize the reader’s choice history. Tests cover a loop through
alternate prose, source revision drift, selection changes, expired
arrivals, exclusions and the remaining budget. Private relationship
changes and thread plans use the separate author workflow below.

### Private route planning

On a single saved or active arrival, **Plan** starts with working prose.
The local picker uses the exact replayed prefix, including this visit
only for unchanged whole-scene prose. Each current thread contributes
its setup, state, latest applicable beat and authored planning fields.
The picker also offers up to 128 recent effective relationship changes.
It omits flags, raw conditions and legacy threads without arrival
identity. Excluded or stale evidence cannot be added. The host checks
the same package grants, route, thread revision, model, working selection
and budget before dispatch and revalidates the response.

In isolated Linux Write, the [narrow Story Memory dock](workspace-examples/private-route-plan.png)
showed an estimate of 1,053 before additions, 1,245 with the thread and
1,321 with both sources. No preview operation contacted the loopback
server. Sending both included the current passage, the signal thread
and Ada’s alliance with Kit. After restart, removing the thread reduced
the estimate to 1,129. That request contained only the passage and
relationship. Each used two messages with no tools, route names, raw
flags or other scene prose. A separate CLI disable before Send blocked
the request in the open window. Hashes of the manuscript, notebook,
structure, routes and thread records matched the originals.

## Consolidation, revision and implementation ownership

Use **Draft → Extract → Validate → Approve** for memory proposals. Extraction reads a pinned source. Validate occurrences, quoted evidence, referenced entities, effect types, time, route eligibility and conflicts against current author-approved state. An approval records actor, source and expected memory head. The author may accept a saved scene and its selected proposals in one reviewed operation. Rejected, speculative and superseded material remains inspectable in author review and is excluded from ordinary canon retrieval. Compare a pinned draft with the author's accepted edit to capture corrections. Recurring observations can become a candidate preference and enter approved guidance through author review. Compare drift against the relevant N7 style context and show the evidence as a review finding.

Track dependencies from source revisions through events, projections, summaries, style examples, threads and saved task previews. On earlier edits, scene moves, restoration or branch changes, show downstream effects and mark affected evidence stale. Rebuild derived state from the baseline and surviving events. Preserve the prior approved revision and allow explicit re-anchoring and review. Treat invalidated routes and drafts independently. Make indexing, staged failures, cancelled extraction and repeated approval safe to retry. Record commits transactionally per authoritative store. For an operation touching the notebook and new memory records, use individually confirmed commits with explicit results or recoverable staging so an interruption cannot masquerade as a full approval.

Keep Markdown, `novel.json`, `story/notes.json`, optional `story/structure.json`, route checkpoints and Writer Style in their existing roles. Project existing canon from the notebook and add only the memory records it cannot already represent. Place new records, versioned event history and review state in a dedicated host-owned project store. A small local SQLite store using the workspace's existing SQLite/FTS support can hold transactional records with rebuildable search indexes. Follow the existing snapshot and alternate boundaries and capture a logical memory revision with its story revision when extending backup or restore. Keep rebuildable indexes separate from the record of author decisions. Reuse generic memory's indexing and review patterns with explicit story and route scope. Ordinary assistant memory and other projects have separate stores and retrieval contracts. [Manuscript history](../crates/qt-novel/src/book.rs) · [Workspace dependencies](dependencies.md) · [Novelist package contract](workbench-sdk.md#host-rendered-manuscript-contributions)

### Snapshots, restore and alternates

Both standalone books and project-backed books copy a defined set of manuscript assets. Extend both paths explicitly to capture a validated logical checkpoint of author decisions, events and the active memory revision under the existing manuscript lock. Omit rebuildable indexes and unrelated `.qt` state. Restore preflight verifies that the checkpoint belongs to the selected story revision before touching live assets. Use the existing pending-restore and recovery snapshot flow so an interrupted restore can recover matching prose and memory. [Standalone history](../crates/qt-novel/src/book.rs) · [Project-backed history](../crates/qt-novel/src/book/project_history.rs)

The [Writer Style profile](novelist-writer-style.md#versions-and-recovery) is included in new checkpoints. A snapshot from before Story Memory has no memory checkpoint. On restore, preserve the newer ledger in the recovery copy and rebuild the active view from the restored manuscript and notebook. Keep newer entries available for author review, with their original provenance and outside the restored story's active context. An alternate starts from the selected checkpoint in its own story scope. Bind its source references to the forked files where the revisions match, and revalidate unresolved references before use. Subsequent approvals and indexes are independent.

Declare the story-memory view and explicit author actions through the reviewed Novelist package. Keep prose, native state evaluation, provider access and guarded writes in the host and `qt-novel`. Respect live package leases at commit and release them while awaiting a provider. Keep ordinary files and recovery usable when the package is unavailable. Export a reader-safe projection of the typed narrative graph and allowed authored variants. Current offline HTML and reader packages are the first publication targets. The same representation supports future Twine/Twee and Ink adapters that check compatibility with each format. Authored offline stories are the baseline. The projection boundary also gives later adaptive storytelling and optional personalized models a place to consume approved memory without substituting for it.

## Acceptance by slice

| Slice | Acceptance |
|---|---|
| **N8a · Evidence and linear context** | Use the notebook, writer's rules, approved style guidance and a versioned scene/chapter/act/novel summary in an existing linear project. Open each cited source. Compile a bounded task against a long synthetic manuscript, cover exact search and scoped optional similarity, reserve output space, and verify that the model sees only the approved preview. Omit a summary, a style excerpt and a canon fact with a planted later reveal. Exercise a plain Markdown project without creating book metadata. |
| **N8b · Canon and revisions** | Extract changes from an edited earlier scene into a review queue. Approve one state change, dismiss a speculative fact, compare and undo the committed revision, and verify transitive stale marks. In standalone and project-backed books, restore a memory-aware snapshot, restore a legacy snapshot, and recover an interrupted restore. Verify that prose and memory agree after each operation. Fork an alternate and verify that its subsequent approvals stay isolated. Check idempotent approval, disable or revoke during analysis, and independent reader, character, narrator and author knowledge. |
| **N8c · Branches and contracts** | Use a fixture with two paths, a merge, a loop, a shared world state reached by different histories, a guarded choice and distinct reader/POV reveals. Compare common and conditional facts at the merge. Run both full prose variants, Back, save/resume and stale-route replay. Confirm that preview and offline export agree on choices and outcomes and that bounded diagnostics carry evidence and coverage. |
| **N8d · Editorial and playtesting** | Check open threads, choice consequences, style drift and candidate preferences from corrections. Run separate continuity, style and narrative reviews and reproducible reader playthroughs with different decision policies. Give an optional model reader only what that route has shown. Check reachability, dead ends, impossible states, knowledge and inventory leaks, time order, emotional and style continuity, endings, repeating beats and loops. Return cited findings and witness routes in author review. |
| **N8e · Consumer and publication integration** | Expose one bounded, source-linked context contract to drafting and editorial roles. Verify per-role authority and optional on-demand expansion. Check branch, world, style and private review data against the reader-safe projection. Test any adapter against the same authored route fixture and report unsupported effects explicitly. |


#### Ordering conditional disclosures

Reader preview binds **Reader learns** and **Characters learn** to the fact
approval. Both default to the cited scene. An eligible source must precede
or coincide with the reveal. Traversal and graph comparison enforce this
order even across a loop. The Legacy Coast desktop check used the seeded
discovery `heard-bell` to approve Kit at Opening and the reader at Merge.
Back removes a reveal when that visit leaves the active path.
