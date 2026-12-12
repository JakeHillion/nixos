// The Eras Deck: one Taylor Swift song per card, each suit an album.
const ranks = ["A", "K", "Q", "J", "10", "9", "8", "7", "6", "5", "4", "3", "2"];
// One song per card, in rank order from ace to two: [song, icon, why].
const suits = [
  ["♠", "rep", "Reputation", [
    ["Look What You Made Me Do", "💀", "The old Taylor can't come to the phone, so the skull will have to take the call. The new Taylor takes the ace."],
    ["...Ready for It?", "🗡️", "She knew he was a killer the first time she saw him. A tiny dagger seems fair warning before the games begin."],
    ["Delicate", "👁️", "She looks into his eyes and wonders if he's thinking of her. At poker, that much eye contact is just asking to be called."],
    ["End Game", "🏆", "A trophy for the big-reputation end game. Nobody's writing a chorus about coming second."],
    ["I Did Something Bad", "😈", "A little devil for doing something bad and then having the nerve to enjoy it. That's also how a good bluff feels."],
    ["Don't Blame Me", "😵", "Love made her crazy and the dizzy face has the spinning room to prove it. Do not operate a poker table under the influence."],
    ["Getaway Car", "🛣️", "The road is wide open, even if the relationship is a dead end. Shotgun, but only as far as the next junction."],
    ["King of My Heart", "🎎", "Two royal dolls for a kingdom of two. Everyone else can keep their fancy cars."],
    ["So It Goes...", "🔮", "All eyes on the magician, please. The crystal ball knows where your chips went, but it's not telling."],
    ["Gorgeous", "🍬", "A sweet for the crush that's got her tongue in knots. Chew first, attempt eye contact later."],
    ["Call It What You Want", "❓", "The question mark wants to know what they're calling this. The song would like it to mind its own business."],
    ["Dancing With Our Hands Tied", "👏", "Two hands, one clap. That's about as much choreography as you can manage when they're tied."],
    ["New Year's Day", "🎉", "The party popper is all glitter; the song is about who's still there to clean it up. That's the keeper."]]],
  ["♥", "lover", "Lover", [
    ["Cruel Summer", "🎤", "A microphone for the confession screamed from the back of the car. The ace of hearts has absolutely no indoor voice."],
    ["Lover", "💍", "A ring for the bridge that turns into vows. Guitar-string scars count as jewellery tonight."],
    ["You Need to Calm Down", "🚨", "A siren for that urge to make somebody else's good time an emergency. Take several seats until it passes."],
    ["ME!", "🦄", "A unicorn for the only one of me. A pair of these at the table would rather spoil the point."],
    ["The Man", "🏛️", "Marble columns for the old boys' club. Funny how the house always thinks the rules are fair."],
    ["The Archer", "💘", "An arrow through a heart for the archer who's also been the prey. It hits a bit differently from this end."],
    ["Paper Rings", "📄", "Start with one sheet of paper and fold until engaged. Much better than betting the jewellery money."],
    ["False God", "🎷", "One saxophone, because apparently even a crisis of faith can sound this smooth."],
    ["London Boy", "☕", "The cup is for high tea, not coffee. We can sort out whether the milk goes in first after the hand."],
    ["I Forgot That You Existed", "🤷", "A shrug for the glorious indifference of forgetting someone. You were saying?"],
    ["Afterglow", "💖", "A sparkling heart for the bit after the row when you admit you blew it out of proportion. The sparkle isn't an excuse."],
    ["It's Nice to Have a Friend", "⛪", "The church bells ring and a friendship gets its wedding verse. A chapel for taking the scenic route to the altar."],
    ["Daylight", "☀️", "Sunshine for the moment love stops looking burning red and turns golden. Even the two of hearts gets a happy ending."]]],
  ["♣", "folklore", "folklore", [
    ["cardigan", "👑", "An old cardigan gets fished out from under the bed and crowned the favourite. Straight to ace, no dry cleaning required."],
    ["exile", "🎹", "A piano for a duet in which the two sides can't agree on whether there were signs. The piano, at least, is listening."],
    ["august", "🍷", "August slips away like a bottle of wine. It was never hers, but somehow she's still the one holding the empty glass."],
    ["betty", "🌹", "A rose for showing up at the party with an apology. James, the flower is not doing the talking for you."],
    ["the 1", "💸", "The pennies are going in the pool and the chips are going in the pot. Neither is bringing back the one that got away."],
    ["the last great american dynasty", "🏯", "A little palace for Holiday House and all the scandal under its roof. An ordinary bungalow would never survive that much gossip."],
    ["my tears ricochet", "🌧️", "A raincloud for the tears that won't stay buried. Even the weather is haunting the wake."],
    ["mirrorball", "⭐", "A star for all those little flashes of light off the mirrorball. Still shining, even if the party's over."],
    ["seven", "🪐", "Love you to the Moon and to Saturn. Saturn supplies the rings, which is quite a lot of jewellery for a seven."],
    ["invisible string", "🍯", "Honey for a thread that's golden and surprisingly sticky. One tug and there go two perfectly good separate lives."],
    ["mad woman", "👹", "A monster mask for the part they cast her in. Funny how upset everyone gets when she plays it back."],
    ["illicit affairs", "🤐", "Zipped lips for a secret that's getting much harder to keep. Whatever you do, don't call her kid."],
    ["peace", "🕊️", "A dove for the one thing she can't promise. It can stay on the card, but there's no guarantee it'll land."]]],
  ["♦", "nineteen", "1989", [
    ["Shake It Off", "🕺", "A dancer for shaking off the haters and, if necessary, the last hand. Please leave your chips on the table."],
    ["Blank Space", "🃏", "A joker for a song that asks if you want to play. Read the small print before she writes your name."],
    ["Style", "💇", "A trip to the hairdresser for that long, slicked-back look. You're on your own for the white T-shirt."],
    ["Wildest Dreams", "💋", "A red lipstick print for the memory she's hoping will stick. It certainly will if it's on your collar."],
    ["Bad Blood", "🦷", "A tooth for a grudge that still has bite. Try getting a plaster to stick to that."],
    ["Out of the Woods", "📸", "A camera for the Polaroid that starts the song's trip down memory lane. Less useful for getting out of actual woods."],
    ["All You Had to Do Was Stay", "☎️", "The phone rings just when she's got used to you being gone. You can call, but don't expect her to call back."],
    ["This Love", "🌑", "A dark moon for a love that comes and goes like the tide. No point bluffing the ocean."],
    ["I Know Places", "😎", "Dark glasses for sneaking past the hunters. If it's your poker face you're hiding, try not to wear them only on a good hand."],
    ["Clean", "🪽", "A wing for the butterflies that turn to dust. Good thing the rain comes along to wash the room out."],
    ["Wonderland", "🐇", "A rabbit for the rush down the rabbit hole. Yes, there were signs; no, stopping to read them was never on the cards."],
    ["New Romantics", "🎶", "Music notes for the national anthem of heartbreak. Everyone knows the chorus, especially after losing a pot on the river."],
    ["Welcome to New York", "🗽", "Lady Liberty welcomes you to New York and to the bottom of the diamonds. The rent still isn't any cheaper."]]],
];
// Twemoji names each file after the emoji's code points, without variation selectors.
const iconFile = e => Array.from(e).map(c => c.codePointAt(0).toString(16)).filter(c => c !== "fe0f").join("-");
// The card for "A♠", "10♥" and so on.
const deckCard = {};
for (const [suit, era, eraName, songs] of suits) {
  songs.forEach(([song, icon, why], i) => {
    deckCard[ranks[i] + suit] = {
      code: ranks[i] + suit, rank: ranks[i], suit, era, eraName, song, why,
      icon: "icons/" + iconFile(icon) + ".svg", red: suit === "♥" || suit === "♦",
    };
  });
}

// Hovering an element with data-card shows the plain card it stands for and why it got its song.
(() => {
  const style = document.createElement("style");
  style.textContent = `
    .card-tip {
      position: fixed; z-index: 2147483646; display: none; gap: 14px; align-items: center; max-width: 420px;
      padding: 12px; border-radius: 12px; background: rgba(14, 8, 26, .96); color: #fdf8ef;
      border: 1px solid rgba(255,255,255,.18); box-shadow: 0 10px 30px rgba(0,0,0,.6);
      font: 15px/1.35 "Trebuchet MS", "Segoe UI", system-ui, sans-serif; pointer-events: none;
    }
    .card-tip.on { display: flex; }
    .card-tip .plain {
      flex: none; position: relative; width: 84px; height: 118px; border-radius: 7px; background: #fffdf7; color: #111;
      box-shadow: 0 2px 6px rgba(0,0,0,.5); font-weight: 800;
    }
    .card-tip .plain.r { color: #d62839; }
    .card-tip .plain i { position: absolute; font-style: normal; line-height: 1; text-align: center; font-size: 17px; }
    .card-tip .plain i:nth-child(1) { top: 6px; left: 7px; }
    .card-tip .plain i:nth-child(3) { bottom: 6px; right: 7px; transform: rotate(180deg); }
    .card-tip .plain b { position: absolute; inset: 0; display: grid; place-items: center; font-size: 44px; }
    .card-tip h4 { margin: 0 0 2px; font-size: 18px; }
    .card-tip small { display: block; color: #ffd36b; margin-bottom: 6px; }
    .card-tip p { margin: 0; color: #d9cfe8; }
  `;
  document.head.appendChild(style);
  const tip = document.createElement("div");
  tip.className = "card-tip";
  document.body.appendChild(tip);
  const names = { A: "Ace", K: "King", Q: "Queen", J: "Jack" };
  const suitNames = { "♠": "Spades", "♥": "Hearts", "♣": "Clubs", "♦": "Diamonds" };
  document.addEventListener("mouseover", e => {
    const el = e.target.closest("[data-card]");
    if (!el) { tip.classList.remove("on"); return; }
    const c = deckCard[el.dataset.card];
    const corner = "<i>" + c.rank + "<br>" + c.suit + "</i>";
    tip.innerHTML =
      '<div class="plain' + (c.red ? " r" : "") + '">' + corner + "<b>" + c.suit + "</b>" + corner + "</div>" +
      "<div><h4>" + c.song + "</h4><small>" + (names[c.rank] || c.rank) + " of " + suitNames[c.suit] + " · " + c.eraName + "</small><p>" + c.why + "</p></div>";
    tip.classList.add("on");
  });
  document.addEventListener("mousemove", e => {
    if (!tip.classList.contains("on")) return;
    const x = Math.min(e.clientX + 16, innerWidth - tip.offsetWidth - 8);
    const y = e.clientY + 16 + tip.offsetHeight > innerHeight ? e.clientY - tip.offsetHeight - 12 : e.clientY + 16;
    tip.style.left = x + "px";
    tip.style.top = y + "px";
  });
})();
