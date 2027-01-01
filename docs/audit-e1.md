# E1 host audit

Source review of PLAN.md E1. Desktop observations below refer to the isolated checks recorded in PLAN, not a new desktop run. Test evidence: target/p5-final/rc-test.log (workspace suite); target/p5-rc/rc-test.log is the subsequent release candidate run. These logs do not establish a fresh interactive or cross-platform qualification.

| ID | Host owner | Evidence and limits |
| --- | --- | --- |
| E1.1 | qt-app layouts.rs, views.rs, graph.rs; qt-core artifacts.rs | PLAN isolated North/South graph, unknown tabs and dirty draft checks. Artifact bindings separate identity from path. |
| E1.2 | qt-app graph.rs, views.rs; qt-core capabilities.rs, artifacts.rs | Separate instances and scene projections; PLAN restart, keyboard source navigation and registry tests. |
| E1.3 | qt-app navigation.rs, desktop/atlas, desktop/activity.rs | PLAN five levels and Back with draft; activity projection and read-only peeks. |
| E1.4 | qt-app graph.rs, graph/arrange.rs, graph/paint.rs | PLAN group movement, loops, undo and isolated rendering. Source links read-only. |
| E1.5 | qt-core documents.rs; qt-app files/recovery.rs | PLAN forced restart, three tabs, conflict comparison and guarded save. SSH/no-session have distinct persistence paths. |
| E1.6 | qt-core activity/journal.rs; qt-app desktop/activity.rs | PLAN two windows, lost lease, missed update and dismissal; snapshots bounded. |
| E1.7 | qt-app navigation.rs, desktop/trail.rs; qt-core projects.rs | PLAN cross-project Back/Forward restart and missing file; launch identity authoritative, no-session skips persistence. |
| E1.8 | qt-core artifacts.rs | Rename/copy/hard-link tests and PLAN notes. Durable object marker required for automatic detection; path-only systems require explicit rename. |
| E1.9 | qt-core decisions/authority.rs, capabilities.rs | Commit-gate revocation and project replacement tests. Check occurs again before effect. |
| E1.10 | qt-core activity.rs, engine.rs; qt-app chat.rs | PLAN locked journal Stop/Escape and retry; no-session separate. |
| E1.11 | qt-core decisions.rs, decisions/authority.rs | PLAN held descriptor, late writes, Undo/Continue refusal. Cross-filesystem backup cannot observe later inode writes. |
| E1.12 | qt-app chat.rs; qt-core engine.rs | PLAN dropped admission channel restores text and attachments. |
| E1.13 | qt-app graph/subscriptions.rs, graph.rs; qt-index | PLAN live notebook rename and code rescan. Closed notebooks need manual refresh. |
| E1.14 | qt-app layouts.rs | PLAN E0 preset migration and unsupported schema 42 preserved. |
| E1.15 | qt-core engine.rs, activity.rs | PLAN saturated/failed journals, dropped receiver, compaction and cancellation; isolated provider. |
| E1.16 | qt-core decisions.rs; qt-app chat.rs | PLAN new run supersedes same-thread pending review, Undo retained. |
| E1.17 | qt-app graph/subscriptions.rs | PLAN built-in and package graph coalescing, distinct camera/selection and hide/reopen. |
| E1.18 | qt-app chat.rs; qt-core engine.rs | PLAN 10,000 delta isolated stream plus bounded receiver and cancellation tests. |
| E1.19 | qt-app graph.rs, views.rs | PLAN simultaneous view changes and hide/reopen. |
| E1.20 | qt-app desktop/atlas.rs, desktop/activity.rs, views.rs | PLAN Compass and Mission Atlas background peek with F6/F7; project and scope unchanged. |
| E1.21 | qt-core decisions.rs, decisions/authority.rs | PLAN two mutation-1 engines, distinct changesets and checkpoints through Undo. |
| E1.22 | qt-core documents.rs, capabilities.rs | PLAN explicit save, stale revision/foreign project/owner budget denial and release. |
| E1.23 | qt-core decisions.rs, activity/journal.rs; qt-app desktop/activity.rs | PLAN two windows, foreign read-only review, local approval/rejection. |
| E1.24 | qt-app views/reference.rs, files.rs | PLAN live unsaved reference, independent zoom/selection, restart and UTF-8 paging. Closed files retain a pin and require reopen. |

## Scope of evidence

ProjectStore supplies durable project identities; ArtifactStore tracks file identity separately from content revisions. The capability registry is the scoped host boundary for graph queries, approved effects and explicit saves. View instances, conversation bindings, activity pins and editor drafts have separate state. The existing PLAN desktop checks explicitly cover project switching, cross-project read-only peeks and deferred review, interrupted recovery, and independent graph instances. The suite log is regression evidence for the final snapshot, not proof of new UI observations.

Remaining limitations include filesystem-dependent rename and late-write detection, manual refresh for closed notebooks, session-local remote navigation, and unqualified platform/accessibility/performance gates tracked in the broader E1 gates. No new desktop checks or production changes were made for this audit.

## Register crosswalk

Each ID below identifies a record in implementation-register.jsonl. The E1 references point to the module and evidence rows above. The broader gates refer to the combined rows indicated.

| Register ID | PLAN line | Evidence row |
| --- | --- | --- |
| `ab8ecccc9343` | 823 | E1.1 |
| `a9afe547ccf3` | 824 | E1.1 |
| `a0600f5b6d56` | 825 | E1.1 |
| `1b45f73e5a35` | 826 | E1.1 |
| `fc9a3375a0b8` | 827 | E1.1 |
| `e5e94b6400fe` | 833 | E1.2 |
| `b2ce019bd1e6` | 834 | E1.2 |
| `04166083abb9` | 835 | E1.2 |
| `7746c858ebfe` | 837 | E1.2 |
| `2867b54b4dd3` | 843 | E1.3 |
| `4345c93fd1ee` | 844 | E1.3 |
| `627dd4930f47` | 850 | E1.4 |
| `36cf873c6124` | 856 | E1.4 |
| `b602507ba2c6` | 860 | E1.4 |
| `bd8471a51402` | 861 | E1.4 |
| `b3b5cac0b311` | 865 | E1.5 |
| `5f9a4560fe37` | 868 | E1.5 |
| `33c9cdefb66a` | 869 | E1.5 |
| `234c3a4b57ec` | 870 | E1.5 |
| `f81efac5e874` | 871 | E1.5 |
| `084bec2d487b` | 877 | E1.6 |
| `b097af40cae7` | 878 | E1.6 |
| `0acbf7ce259f` | 879 | E1.6 |
| `b986d5ba6c55` | 885 | E1.7 |
| `37cc4beeca01` | 891 | E1.8 |
| `14ed3ac94009` | 895 | E1.9 |
| `fdf373438d09` | 901 | E1.10 |
| `e400d895e595` | 907 | E1.11 |
| `93531ddf75f8` | 913 | E1.12 |
| `59638dffaf94` | 919 | E1.13 |
| `01d12dab8acd` | 927 | E1.14 |
| `3d88b713bf3f` | 933 | E1.15 |
| `a2fa757718ad` | 934 | E1.15 |
| `58e4f4112e34` | 940 | E1.16 |
| `d41d0895c902` | 946 | E1.17 |
| `3306585e4c38` | 952 | E1.18 |
| `0ec77a91d361` | 958 | E1.19 |
| `086d7b4458f2` | 962 | E1.20 |
| `7e63fe97f043` | 968 | E1.21 |
| `f5cb15368852` | 972 | E1.22 |
| `e1fe47f58d19` | 978 | E1.23 |
| `b020da27611a` | 984 | E1.24 |
| `7ec598f286bc` | 992 | E1.1–3, E1.5–9, E1.21–24 |
| `f75972573168` | 993 | E1.2, E1.9, E1.22 |
| `e79f1ab2f088` | 994 | E1.6, E1.10, E1.15, E1.20, E1.23 |
| `a95e64369a2d` | 995 | E1.1–4, E1.14, E1.17, E1.19, E1.24 |
| `da274a33ad63` | 996 | E1.3–9, E1.20–24 |
