# The three seconds after a rescue

You're a gingerbread man in a living room built for giants, and Santa has just caught you. You hang on the Christmas tree, frozen. An angel flies up to thaw you. Santa's sleigh is right beside you both. Are you free?

![The explainer page: the room from above, with six frozen hiders on the tree and a Santa chasing an angel](explainer.png)

lightandxmas is a multiplayer game of freeze tag, written in Rust. Santa tags hiders, and hiders thaw each other. I wrote a page that runs its rules in JavaScript, in one of its own rooms seen from above, where you can play a round and turn the rules off. It's [explainer.html](explainer.html). GitHub shows that file as source, so download it and open it in a browser.

This post is about one rule that answers the question above. A thawed hider can't be tagged again [for three seconds](https://github.com/andrewyao/lightandxmas/blob/0a3815772aa6ea4c72797d02509e5e9e965fc32a/crates/game/src/rules.rs#L327 "pub const THAW_GRACE_SECS: u32 = 3;"). I removed it to see what it was worth, and in ordinary rounds the answer was very little.

## What a tag needs

A tag is one function, and Santa has to pass every line of it:

```rust
dist < tuning.catch_dist
    && (hider.y - seeker.y).abs() < CATCH_HEIGHT
    && (dist == 0.0 || facing(seeker.yaw).dot(to) >= dist * CATCH_HALF_ANGLE.cos())
    && in_sight(seeker, hider, world)
```

So you must be [within reach](https://github.com/andrewyao/lightandxmas/blob/0a3815772aa6ea4c72797d02509e5e9e965fc32a/crates/game/src/rules.rs#L377 "pub fn can_catch(seeker: Body, hider: Body, world: &World, tuning: Tuning) -> bool {"), within one unit of his height, no more than 30 degrees off his nose, and with nothing solid between you. A unit is about 10 cm in the toy room. His reach is about 2 units on the middle setting.

A thaw asks for less. [Any free hider](https://github.com/andrewyao/lightandxmas/blob/0a3815772aa6ea4c72797d02509e5e9e965fc32a/crates/game/src/rules.rs#L371 "pub fn can_thaw(rescuer: Body, frozen: Body) -> bool {") who comes within 1.2 units, at about the same height, sets you free. The frozen hang 4.5 units up, and each has a launch pad below. A friend who runs onto the pad is thrown past you and thaws you on the way.

## What the grace is for

The room runs 20 times a second. In each tick it moves everyone, then handles thaws, then gifts, then [catches](https://github.com/andrewyao/lightandxmas/blob/0a3815772aa6ea4c72797d02509e5e9e965fc32a/crates/game/src/authority.rs#L760 "            r.catch(now, step);"). Catches come after thaws, so a hider freed at the start of a tick can be tagged at the end of it. The guard against that is one line in the thaw:

```rust
a.state.status = Status::Active;
a.safe_until = now.plus(secs(THAW_GRACE_SECS));
```

The catch then skips anyone whose `safe_until` is still ahead.

I set up the worst case in the game's own code. Santa hovers beside a frozen hider, an angel hangs on the other side, and nobody steers for ten seconds. With the three seconds in place there were 3 thaws and 2 tags, and the hider was free at the end of 198 of the 200 ticks.

With no grace there were 200 thaws and 200 tags. The hider was free at the end of none of them. Each rescue was undone in its own tick, before a snapshot could show it. Santa and the angel each earned 2 points a tick for it, 400 in all.

That scene is artificial. The game's own controls [always fly Santa forward](https://github.com/andrewyao/lightandxmas/blob/0a3815772aa6ea4c72797d02509e5e9e965fc32a/crates/client/src/input.rs#L284 "    /// move forward and back, and Santa always forward; A/D turn, by `spin`."), so a player can't park there. The room itself doesn't insist on it, so a modified client could.

## What it does in a whole round

Then I played whole rounds. The game crate has no clock, sockets or outside randomness, so it runs headless. I played 1,200 rounds with the grace and 1,200 without, with 8 players on Medium and a bot in every seat, and counted how many thawed hiders were tagged again within six seconds.

| Frozen hiders | 3 s of grace | No grace |
| --- | --- | --- |
| Up on the tree, as in the game | 43.5% | 44.2% |
| On the floor | 37.5% | 53.0% |

The first row is today's game, and removing the rule barely changes it. My reading is that thawed hiders drop onto a pad and bounce, so they spend little time at Santa's height either way. The grace also doesn't send Santa away. In 17% of all thaws the hider was tagged within three ticks of the grace running out.

The second row is there because of the history. In the first few commits a caught hider froze on the spot, and there was no grace. [One commit](https://github.com/andrewyao/lightandxmas/commit/98a1687dfac44ab55b40c1834b0c2ce2aaddd3c1) brought in the Christmas tree, gathered the frozen on the floor under it, and added the three seconds. About ten hours later [another](https://github.com/andrewyao/lightandxmas/commit/664ca8b4609d3bfc2abca63db213ef7594df1b3f) hung them on the tree. I put the old floor positions back into today's rules, and there the grace does a lot. Without it the share tagged again goes from 37.5% to 53.0%.

So the grace was written for a game where the rescued stood on the floor, and since the move up the tree it matters much less to these bots. There is still a case for it. It costs one field per player, and without it a hovering Santa can undo every rescue.

These are bots playing bots. People may guard the tree more stubbornly, and I have no numbers for them.

## Harder means fewer Santas

The host picks the number of players and a difficulty, and bots fill the empty seats. Hard sounds like it should add Santas. It takes them away:

```rust
Difficulty::Easy => 3,
Difficulty::Medium => 4,
Difficulty::Hard => 5,
```

That is [players per Santa](https://github.com/andrewyao/lightandxmas/blob/0a3815772aa6ea4c72797d02509e5e9e965fc32a/crates/game/src/rules.rs#L70 "pub fn players_per_santa(difficulty: Difficulty) -> u8 {"), so 20 players get six Santas on Easy and four on Hard. Hard makes up for it elsewhere. Hiders run slower, and [the bots](https://github.com/andrewyao/lightandxmas/blob/0a3815772aa6ea4c72797d02509e5e9e965fc32a/crates/game/src/bots.rs#L151 "Difficulty::Hard => Skill {") play better.

## Where the rules run

Each room is one Cloudflare Durable Object, a small server instance with its own memory. It owns the sockets and calls the game 20 times a second. The game crate only sees bytes and tick numbers, which is why the same code runs in the object, in a plain server, in the browser's prediction and in my 1,200 rounds.

The page steps through one rescue with the bytes a real room produced. A player's input is 17 bytes, and the news that someone was thawed is 4.

## My learnings

- A rule can outlive its reason. The grace mattered when the frozen stood on the floor. Since they moved onto the tree it changes little in whole rounds, and nothing in the code says so.
- Test a rule in its worst case and in ordinary play. The hovering Santa made the grace look essential, and 1,200 rounds made it look nearly useless. Both are true.
- The order inside a tick is a rule too. Thaws before catches means a rescue can be undone before anyone sees it.
- A pause has to move every deadline. While measuring I found that pausing moves the end of the grace but [not the time a frozen hider thaws alone](https://github.com/andrewyao/lightandxmas/blob/0a3815772aa6ea4c72797d02509e5e9e965fc32a/crates/game/src/authority.rs#L862 "                    later(&mut a.safe_until);"). After a one-minute pause, a hider with 36 seconds left thawed one tick after play resumed. That bug is still there.
- Check the readme against the rules. This one still says "You play Santa" and "Bots always hide". The code draws the Santas from people and bots alike, and there can be several.
