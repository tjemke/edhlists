export const meta = {
  name: 'tui-blind-rating',
  description: 'Blind testers rate the browser across its known use cases and sizes; issues reproduced, trade-offs between use cases weighed',
  whenToUse: 'After a change to the browser (crates/edh-scout/src/tui*), before handing it over: rates every use case, not only the one changed, so a layout that helps one task and hurts another shows up. About 80K tokens a tester; all scenarios are ~9 testers. args: { focus: what changed (for the report), scenarios: ids to run (default all), variants: [{name, binary}] to compare builds blind (default: one, the release build), testers: per scenario and variant (default 1), decks/cache/root/base: where things are, when the defaults found by Prepare (a big untracked *.sqlite in the repository, a folder with cards.json.gz) do not fit }. Ends with a report path and suggestions for the workflow itself: file the ones worth doing in TODO.md (section on the rating workflow), and repeat after fixes until every scenario the change touches rates 8+ on task ease.',
  phases: [
    { title: 'Prepare', detail: 'build, set up the harness, probe which scenarios start offline, export a decklist for check' },
    { title: 'Test', detail: 'one blind tester per scenario, size and variant: screen only, no code or docs' },
    { title: 'Reproduce', detail: 'with the code: reproduce each reported bug, classify every issue' },
    { title: 'Report', detail: 'scores per use case, conflicts between use cases, ranked changes' },
    { title: 'Retrospective', detail: 'what this run says about the workflow and harness themselves: suggested changes' },
  ],
}

// The harness: tui-blind-rating/ux.sh beside this file (see the README there). Every tester gets its
// own display, tmux server and copy of the deck database, and the app runs --offline from the
// shared cache. No path here is fixed: Prepare finds the repository the session works in.
// args (all optional): focus, scenarios, variants, testers (see whenToUse); root: the repository;
// decks: the deck database; cache: edh-scout's cache folder; base: where run folders go.
const A = args || {}
const TESTERS = A.testers || 1

// The use cases we know of. Goals say what a user wants, never which keys do it: finding out is
// the test. `{commander}` and `{decklist}` are filled in by Prepare. Several sizes where the
// layout changes with the width (picks column beside the list, stacked panes).
const SCENARIOS = [
  {
    id: 'one-commander',
    who: 'a player who has a commander and wants a deck list to build at their table\'s power level',
    args: ['scout', '{commander}'],
    sizes: [[180, 45], [120, 40]],
    goals: [
      'Find the deck that best fits the power level the app is aiming for, and say why it ranks where it does.',
      'Read that deck\'s whole list of cards, grouped as the app groups them, and find how many lands and how much ramp it runs.',
      'Compare it with the next two decks: which one is cheapest to play against (least salty), which one is strongest?',
      'Save that deck\'s decklist to a file.',
    ],
    weigh: 'details and decklist matter most here; the deck list is for choosing',
  },
  {
    id: 'package-across',
    who: 'a player who owns a few staples and wants decks of any commander that play all of them',
    args: ['scout', '-T', '!"Sol Ring" or !"Smothering Tithe" or !"Arcane Signet"=3'],
    sizes: [[180, 45], [230, 55]],
    goals: [
      'Find out which commanders have the most decks that play all three cards.',
      'Narrow the search to one of those commanders and start it.',
      'Start again, and search for decks that play at least 2 of the 3 cards instead, for any commander.',
      'From one of the decks shown, add a fourth card it plays to the cards searched for, and search again.',
    ],
    weigh: 'the deck list (commanders\' names) and the cards column matter most; details are for checking a deck',
  },
  {
    id: 'package-one',
    who: 'a player tuning one commander\'s deck who wants to see which of its lists play certain cards',
    args: ['scout', '{commander}', '-T', '!"Sol Ring" or !"Arcane Signet" or !"Command Tower"=2+'],
    sizes: [[160, 45]],
    goals: [
      'Say how many of the three cards the top decks play, and which card a deck that plays only two lacks.',
      'Change the search so every deck must play all three, and start it.',
      'Drop one of the cards from the search and search again.',
    ],
    weigh: 'the cards column and the decklist marking matter most',
  },
  {
    id: 'favorites',
    who: 'a player who keeps a shortlist of decks they liked',
    args: ['scout', '{commander}'],
    sizes: [[160, 45]],
    goals: [
      'Mark two decks you like so you can find them again.',
      'Show only the decks you marked, then all of them again.',
      'Unmark one of them, and say how many marked decks there are now.',
    ],
    weigh: 'the deck list and the header\'s counts matter most',
  },
  {
    id: 'favorites-view',
    who: 'a player coming back to the decks they marked before',
    args: ['favorites'],
    sizes: [[160, 45]],
    goals: [
      'Say which decks are on your shortlist and which commanders they are for.',
      'Find the one that best fits the power level the app is aiming for, and read its decklist.',
    ],
    weigh: 'the deck list and details matter equally',
  },
  {
    id: 'check-deck',
    who: 'a player who built a deck and wants to know how strong it is and what to change',
    args: ['check', '{decklist}'],
    sizes: [[120, 40], [100, 30]],
    goals: [
      'Say how strong the deck is, what bracket it falls in and why.',
      'Say whether its mana base is sound: how often it can cast its commander on time, whether it has enough lands and ramp.',
      'Find the cards that push it up a bracket or make it saltier, if any.',
    ],
    weigh: 'the details matter most; there is only one deck',
  },
  {
    id: 'portrait',
    who: 'a player on a narrow, tall terminal (a phone over ssh, a split screen)',
    args: ['scout', '{commander}'],
    sizes: [[90, 50]],
    goals: [
      'Find the deck that best fits the power level the app is aiming for.',
      'Read its decklist, then go back to the list of decks.',
      'Find out what the columns of the list of decks mean.',
    ],
    weigh: 'whatever fits; nothing should be cut so far it can\'t be read',
  },
  {
    id: 'ranking',
    who: 'a player who wants the strongest decks first rather than those closest to a target',
    args: ['scout', '-T', '!"Sol Ring" or !"Smothering Tithe" or !"Arcane Signet"=3'],
    sizes: [[180, 45]],
    goals: [
      'Say how the decks are ranked now and what the ranking takes into account.',
      'Rank them by strength instead, and say which deck is now first.',
      'Show only decks that fit the target, and say how many there are.',
      'Say whether the same commander\'s decks are kept together or spread out, and change that.',
    ],
    weigh: 'the header and the list matter most',
  },
]

const wanted = A.scenarios ? SCENARIOS.filter(s => A.scenarios.includes(s.id)) : SCENARIOS
if (A.scenarios) {
  const unknown = A.scenarios.filter(id => !SCENARIOS.some(s => s.id === id))
  if (unknown.length) log(`unknown scenarios, skipped: ${unknown.join(', ')}`)
}

phase('Prepare')
const prep = await agent(
  `Prepare a blind usability run of edh-scout's browser. Change no file in the repository.

0. The repository: ${A.root ? A.root : 'git rev-parse --show-toplevel, from your working directory'}.
   Return it as \`root\`; ROOT below. The harness is $ROOT/.claude/workflows/tui-blind-rating/ux.sh
   (UX below).
1. RUN=${A.base ? A.base : '${XDG_CACHE_HOME:-$HOME/.cache}/tui-rating'}/$(date -u +%Y-%m-%d-%H%M);
   mkdir -p $RUN; return it as \`run\`. (Outside the repository: runs are big and disposable.)
2. The binaries to test: ${A.variants
      ? `these, by name: ${JSON.stringify(A.variants)} (build none; check each exists).`
      : `the working tree's release build: cargo build --release -p edh-scout in $ROOT (if memory runs
   out, add -j1); the binary is release/edh-scout under the target directory cargo metadata
   --format-version 1 --no-deps reports (target_directory). One variant, named "current".`}
   Return them as \`variants\` [{name, binary}].
3. The data. ${A.decks
      ? `The deck database: ${A.decks}.`
      : `The deck database: look for a big *.sqlite in $ROOT first (find $ROOT -maxdepth 2 -name
   '*.sqlite', usually untracked, often several): take the biggest whose deck table has rows
   (sqlite3, or python's sqlite3 module: SELECT count(*) FROM deck). Failing that, the app's own
   state folder (decks.sqlite under its state dir; edh-scout --help names the defaults).`}
   ${A.cache
      ? `The cache: ${A.cache}.`
      : `The cache: a folder holding cards.json.gz, in $ROOT (often untracked, e.g. $ROOT/edh-scout) or
   the app's default cache folder.`}
   Return both as \`decks\` and \`cache\`. Run: $UX setup $RUN <first variant's binary> <decks> <cache>
   (setup copies one binary; for every other variant, cp its binary to $RUN/bin/edh-scout-<name>).
4. A commander for {commander}: try, in order, "jodah the unifier", "thorin king of durin",
   "tom bombadil", "y'shtola night's blessed", with
     timeout 120 $RUN/bin/edh-scout scout <name> --offline --cache-dir <cache> --state-dir $RUN/probe --plain --top 3
   (mkdir $RUN/probe and cp the database to $RUN/probe/decks.sqlite first). The first that lists
   at least 10 decks is \`commander\` (as typed).
5. A decklist for {decklist}: rerun that command with --export $RUN/export, and return the path of
   a decklist file it wrote (not report.md) as \`decklist\`.
6. Each of these scenarios' commands must start offline. For each, fill in {commander} and
   {decklist}, and run it the same way (--plain, and --top 3 unless it is check, which has no
   --top; timeout 180). A scenario is \`ok\` if it prints a ranked table; else give the last error
   line as \`why\`.
   ${JSON.stringify(wanted.map(s => ({ id: s.id, args: s.args })))}
7. rm -rf $RUN/probe. git -C $ROOT log --oneline -1, and git -C $ROOT status --short | grep crates/ | head:
   return \`code\` ("<commit> <subject>", plus "with uncommitted changes" if any).`,
  {
    label: 'prepare',
    schema: {
      type: 'object',
      properties: {
        root: { type: 'string' },
        run: { type: 'string' },
        decks: { type: 'string' },
        cache: { type: 'string' },
        variants: { type: 'array', items: { type: 'object', properties: { name: { type: 'string' }, binary: { type: 'string' } }, required: ['name', 'binary'] } },
        commander: { type: 'string' },
        decklist: { type: 'string' },
        scenarios: { type: 'array', items: { type: 'object', properties: { id: { type: 'string' }, ok: { type: 'boolean' }, why: { type: 'string' } }, required: ['id', 'ok'] } },
        code: { type: 'string' },
        notes: { type: 'string', description: 'anything worth knowing that went differently' },
        error: { type: 'string', description: 'only if the run cannot go ahead' },
      },
      required: ['root', 'run', 'variants', 'scenarios'],
    },
  },
)
if (!prep || !prep.run || !prep.variants || !prep.variants.length) return { error: prep ? (prep.error || 'prepare returned no run') : 'prepare failed' }
if (prep.error || prep.notes) log(`prepare: ${prep.error || ''} ${prep.notes || ''}`)
const RUN = prep.run
const ROOT = prep.root
const UX = `${ROOT}/.claude/workflows/tui-blind-rating/ux.sh`
const fill = a => a.replace('{commander}', prep.commander || '').replace('{decklist}', prep.decklist || '')
const okIds = new Set(prep.scenarios.filter(s => s.ok).map(s => s.id))
for (const s of prep.scenarios.filter(s => !s.ok)) log(`scenario ${s.id} dropped: it doesn't start offline (${s.why || 'no reason given'})`)

// One tester per scenario × size × variant × repeat. Variants are named neutrally to the testers.
const jobs = []
for (const s of wanted.filter(s => okIds.has(s.id))) {
  for (const [cols, rows] of s.sizes) {
    prep.variants.forEach((v, vi) => {
      for (let t = 0; t < TESTERS; t++) {
        jobs.push({ s, cols, rows, v, vi, t, name: `${s.id}-${cols}x${rows}-${v.name}-${t + 1}` })
      }
    })
  }
}
log(`${jobs.length} testers: ${jobs.map(j => j.name).join(', ')}`)

const ISSUE = {
  type: 'object',
  properties: {
    what: { type: 'string', description: 'what went wrong or got in the way, one sentence' },
    quote: { type: 'string', description: 'the screen text it is about, verbatim' },
    severity: { type: 'string', enum: ['blocker', 'major', 'minor'] },
    kind: { type: 'string', enum: ['bug', 'not-discoverable', 'confusing', 'cramped', 'jargon', 'slow', 'other'] },
    part: { type: 'string', description: 'header, deck list, details, decklist, package column, dialog, status line, footer, or other' },
    steps: { type: 'string', description: 'for a bug: the keys pressed from a fresh start to see it' },
  },
  required: ['what', 'severity', 'kind', 'part'],
}
const REPORT = {
  type: 'object',
  properties: {
    goals: { type: 'array', items: { type: 'object', properties: {
      goal: { type: 'string' }, done: { type: 'boolean' }, tries: { type: 'integer' },
      guessed: { type: 'string', description: 'what you had to guess, if anything' },
    }, required: ['goal', 'done', 'tries'] } },
    parts: { type: 'array', description: 'each part of the screen you looked at', items: { type: 'object', properties: {
      part: { type: 'string' },
      needed: { type: 'boolean', description: 'did these goals need it?' },
      rating: { type: 'integer', minimum: 1, maximum: 10, description: 'how well it served these goals at this size' },
      note: { type: 'string' },
    }, required: ['part', 'needed', 'rating'] } },
    issues: { type: 'array', items: ISSUE },
    ratings: { type: 'object', properties: {
      task_ease: { type: 'integer', minimum: 1, maximum: 10 },
      layout_for_task: { type: 'integer', minimum: 1, maximum: 10 },
      header: { type: 'integer', minimum: 1, maximum: 10 },
      overall: { type: 'integer', minimum: 1, maximum: 10 },
    }, required: ['task_ease', 'layout_for_task', 'header', 'overall'] },
    top_changes: { type: 'array', items: { type: 'string' }, maxItems: 3 },
  },
  required: ['goals', 'parts', 'issues', 'ratings', 'top_changes'],
}

const testerPrompt = (j, dir) => `You are a usability tester for a terminal app you have never seen, judging it only from what's on
the screen. Do NOT read source code, docs, READMEs, config or any other file under ${ROOT} or
elsewhere, and don't search the filesystem; use only the three scripts below and the screenshots
they make.

The app browses Magic: The Gathering Commander decklists and scores them. You are ${j.s.who}. It
runs offline in this test, from a cache: something that needs a page never downloaded can fail.
If that happens, judge only whether the app tells you clearly, and carry on.

Scripts (run with Bash):
- ${dir}/start.sh: (re)starts the app fresh, in a ${j.cols}×${j.rows} terminal; takes up to 30 s.
  Run it first, and again whenever you need a fresh start.
- ${dir}/keys.sh KEY [KEY...]: presses keys, one argument each: letters as themselves (c, q),
  Up Down Left Right Space Enter Escape Tab BTab PageUp PageDown Home End BSpace.
- ${dir}/look.sh: prints the screen as text and saves a screenshot, printing its path. The text
  loses colours and the highlighted cursor: open the screenshot with the Read tool to see where the
  cursor is or what's highlighted, and do so regularly.

Your goals, as a user who wants them done (find out how from the screen alone):
${j.s.goals.map((g, i) => `${i + 1}. ${g}`).join('\n')}

Rate as this user, for these goals, at this size: a part of the screen these goals don't need
isn't worse for being there (say so: needed=false), and a term you didn't need to understand is
not an issue unless it got in your way. Ratings, 1-10:
  10 obvious and pleasant, would use it daily · 8 small snags, never stuck · 6 got there by
  guessing · 4 many tries, or gave up on part · 2 couldn't.
For a bug, give the keys from a fresh start that show it. Quote the screen text you mean.`

// The testers' folders, made in one go (a tester sees only its own three scripts).
const quote = a => `'${a.replace(/'/g, `'\\''`)}'`
const made = await agent(
  `Run these, one by one, and report any that fails, with its output:
${jobs.map(j => `${j.vi === 0 ? '' : `UX_BIN=${RUN}/bin/edh-scout-${j.v.name} `}${UX} tester ${RUN} ${j.name} ${j.cols} ${j.rows} ${j.s.args.map(a => quote(fill(a))).join(' ')}`).join('\n')}`,
  { label: 'testers', phase: 'Prepare', effort: 'low' },
)
log(`testers set up: ${String(made).slice(0, 200)}`)

phase('Test')
const results = await pipeline(
  jobs,
  j => agent(testerPrompt(j, `${RUN}/${j.name}`), { label: `test:${j.name}`, phase: 'Test', schema: REPORT })
    .then(r => r && { ...r, tester: j.name, scenario: j.s.id, size: `${j.cols}x${j.rows}`, variant: j.v.name }),
)
const reports = results.filter(Boolean)
const lost = jobs.length - reports.length
if (lost) log(`${lost} tester(s) returned nothing; their scenarios are under-covered`)

// Every issue, with who saw it: the barrier is for reproducing them together, deduplicated.
const issues = reports.flatMap(r => r.issues.map(i => ({ ...i, tester: r.tester, scenario: r.scenario, size: r.size, variant: r.variant })))

phase('Reproduce')
const BATCH = 12
const batches = []
for (let i = 0; i < issues.length; i += BATCH) batches.push(issues.slice(i, i + BATCH))
const VERDICTS = {
  type: 'object',
  properties: {
    verdicts: { type: 'array', items: { type: 'object', properties: {
      index: { type: 'integer' },
      class: { type: 'string', enum: ['bug', 'ux', 'pre-existing-ux', 'offline-artefact', 'tester-error', 'duplicate'] },
      reproduced: { type: 'boolean', description: 'for a bug: seen again with the harness' },
      cause: { type: 'string', description: 'file:line or the behaviour behind it, when found' },
      note: { type: 'string' },
    }, required: ['index', 'class'] } },
  },
  required: ['verdicts'],
}
const verdicts = await parallel(batches.map((b, bi) => () => agent(
  `Blind testers of edh-scout's browser reported these issues (JSON, indexed). You may read the code
(${ROOT}/crates/edh-scout/src/tui.rs, tui/*.rs, main.rs, scout.rs) and the README.

For each issue, decide its class:
- bug: the app does something wrong. Reproduce it: ${UX} tester ${RUN} repro-${bi} <cols> <rows> <args>
  with the scenario's size and args (args per scenario: ${JSON.stringify(Object.fromEntries(wanted.map(s => [s.id, s.args.map(fill)])))}),
  then ${RUN}/repro-${bi}/start.sh, keys.sh and look.sh as the tester did. Say whether you saw it.
- ux: it works as built, but the design got in the way; pre-existing-ux if the focus of this run
  (${A.focus || 'not given'}) didn't touch it (git -C ${ROOT} diff shows what's uncommitted).
- offline-artefact: only because the test runs offline from a partial cache.
- tester-error: the tester misread the screen, and the screen was clear (quote it).
- duplicate: another issue in this list says the same; note its index.
Try to refute each claim before accepting it. When done: ${UX} stop ${RUN} repro-${bi}

${JSON.stringify(b.map((x, i) => ({ index: i, ...x })))}`,
  { label: `reproduce:${bi + 1}/${batches.length}`, phase: 'Reproduce', schema: VERDICTS },
).then(v => ({ batch: b, verdicts: v ? v.verdicts : [] }))))
const judged = verdicts.filter(Boolean).flatMap(({ batch, verdicts: vs }) =>
  batch.map((x, i) => ({ ...x, verdict: vs.find(v => v.index === i) || { class: 'unverified' } })))

phase('Report')
const report = await agent(
  `Write the report of a blind usability run of edh-scout's browser, in Markdown, to
${RUN}/report.md, and return its path. Code: ${prep.code || 'unknown'}. Focus: ${A.focus || 'none given'}.
Variants: ${JSON.stringify(prep.variants.map(v => v.name))}. Scenarios dropped: ${JSON.stringify(prep.scenarios.filter(s => !s.ok))}.

Scenarios (who, goals, and which parts matter most for them):
${JSON.stringify(wanted.filter(s => okIds.has(s.id)).map(s => ({ id: s.id, who: s.who, weigh: s.weigh })))}

The testers' reports: ${JSON.stringify(reports)}
Their issues, classified after reproducing: ${JSON.stringify(judged)}

Sections:
1. Scores: a table per scenario and size (and variant): goals done/tries, task_ease,
   layout_for_task, header, overall. Mark every task_ease under 8.
2. Per part of the screen: its ratings where testers needed it, by scenario. A part rated low only
   where it wasn't needed is not a problem; say where it was.
3. Conflicts between use cases: where what one scenario wants from the space or the keys costs
   another (e.g. the deck list wanting width the details need). Name both sides with their scores.
4. Bugs (reproduced, with causes), then design issues by how many testers and scenarios hit them,
   split into those the focus touched and pre-existing ones. Leave out tester errors and offline
   artefacts, but count them.
5. With variants: which one each scenario's testers rated higher, per rating; testers didn't know.
6. The three to five changes that would raise the lowest task_ease scores without lowering
   another scenario's, each with the scenarios it helps and any it risks.
Keep the testers' quotes. Be plain about how many testers each claim rests on.`,
  { label: 'report', phase: 'Report' },
)

// What the run says about the workflow and the harness, while their folders are still there.
phase('Retrospective')
const RETRO = {
  type: 'object',
  properties: {
    suggestions: { type: 'array', items: { type: 'object', properties: {
      change: { type: 'string', description: 'the change, concretely: which file, which step or prompt, what to do' },
      why: { type: 'string', description: 'the evidence from this run (quote it)' },
      files: { type: 'array', items: { type: 'string' } },
      size: { type: 'string', enum: ['small', 'medium', 'large'] },
      worth: { type: 'string', enum: ['worth doing', 'maybe', 'probably not'] },
    }, required: ['change', 'why', 'files', 'size', 'worth'] } },
  },
  required: ['suggestions'],
}
const retro = await agent(
  `You review a blind usability run of edh-scout's browser for what it says about the run itself:
the workflow (${ROOT}/.claude/workflows/tui-blind-rating.js) and its harness
(${UX}, and README.md beside it). Not the app: its findings are in ${RUN}/report.md.
Read both files, the report, and the testers' folders under ${RUN} (screenshots per tester, args).

Evidence from this run:
- Prepare: ${JSON.stringify({ notes: prep.notes, error: prep.error, scenarios: prep.scenarios })}
- Setting up the testers: ${JSON.stringify(String(made).slice(0, 2000))}
- Testers that returned nothing: ${lost}
- Issues classed as tester errors, offline artefacts or unverified (often a gap in the brief, the
  scenario or the harness): ${JSON.stringify(judged.filter(i => ['tester-error', 'offline-artefact', 'unverified'].includes(i.verdict.class)))}
- What the reproducers noted: ${JSON.stringify(judged.map(i => i.verdict.note).filter(Boolean).slice(0, 60))}
- Goals testers didn't reach or guessed at: ${JSON.stringify(reports.map(r => ({ tester: r.tester, goals: r.goals.filter(g => !g.done || g.guessed) })))}

Suggest incremental changes that would make the next run more accurate, cheaper or easier to act
on: a scenario or goal that misled testers or missed a known use case (the README lists them),
sizes worth adding or dropping, the rating scale, the harness (startup, screenshots, offline
gaps), the reproduce and report prompts, cost. Each with its evidence from this run; nothing
speculative, and nothing already done in the files. Change no file.`,
  { label: 'retrospective', phase: 'Retrospective', schema: RETRO },
)

await agent(`Run: ${UX} stop ${RUN}`, { label: 'cleanup', phase: 'Retrospective', effort: 'low' })
return { run: RUN, report, testers: reports.length, issues: issues.length, workflow_suggestions: retro ? retro.suggestions : [] }
