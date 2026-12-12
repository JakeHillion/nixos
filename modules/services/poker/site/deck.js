// The Poker Face deck: one Lady Gaga song per card, each suit an era.
const ranks = ["A", "K", "Q", "J", "10", "9", "8", "7", "6", "5", "4", "3", "2"];
// One song per card, in rank order from ace to two: [song, icon, why].
const suits = [
  ["♠", "fame", "The Fame", [
    ["Poker Face", "🃏", "The song the whole night is named after takes the top card. \"Can't read my poker face\" is also sound strategy."],
    ["The Fame", "🏆", "The title track rules its own suit. A trophy, because fame."],
    ["Paparazzi", "📸", "The queen of the era is always camera-ready: a flashbulb for \"Paparazzi\"."],
    ["Just Dance", "🕺", "Her first single, the young knave that started it all."],
    ["LoveGame", "💘", "A game of love, played with a heart and an arrow."],
    ["Starstruck", "⭐", "A star for \"Starstruck\"."],
    ["Beautiful, Dirty, Rich", "💸", "Money with wings, which is what it does at a poker table."],
    ["Money Honey", "🍯", "Honey for \"Money Honey\"."],
    ["Boys Boys Boys", "😎", "Cool shades for the boys."],
    ["Eh, Eh", "🤷", "A shrug, because there's nothing else she can say."],
    ["Paper Gangsta", "📄", "A sheet of paper for the paper gangsta."],
    ["Brown Eyes", "👁️", "An eye for \"Brown Eyes\"."],
    ["Summerboy", "☀️", "The lowest card gets the lightest song: sunshine for \"Summerboy\"."]]],
  ["♥", "btw", "Born This Way", [
    ["Born This Way", "🦄", "The anthem of the era takes the ace. The unicorn is for \"Highway Unicorn\", and for the one keeping an eye on this table."],
    ["Judas", "🗡️", "The king's betrayal: a dagger for \"Judas\"."],
    ["Marry the Night", "💍", "A ring for \"Marry the Night\"."],
    ["The Edge of Glory", "🎷", "A saxophone for Clarence Clemons' solo on the track, one of his last recordings."],
    ["You and I", "🎹", "A piano, where she so often plays it."],
    ["Bloody Mary", "🍷", "A glass of red for \"Bloody Mary\", which found a second life as the Wednesday dance."],
    ["Hair", "💇", "A haircut for \"Hair\"."],
    ["Americano", "☕", "A coffee for \"Americano\"."],
    ["Highway Unicorn", "🛣️", "The open road for \"Highway Unicorn (Road to Love)\"."],
    ["Bad Kids", "😈", "A little devil for the bad kids."],
    ["Electric Chapel", "⛪", "A chapel for \"Electric Chapel\"."],
    ["Government Hooker", "🏛️", "A government building. The Ministry of Stopping When the Fun Stops sends its regards."],
    ["Scheiße", "💀", "A skull: the title is German for something we can't print on a family-friendly poker site."]]],
  ["♣", "monster", "The Fame Monster & ARTPOP", [
    ["Bad Romance", "💋", "The biggest hit of the Monster era takes the ace: lips for the romance."],
    ["Monster", "👹", "The monster rules the Monster suit."],
    ["Alejandro", "🌹", "A rose for the Latin-tinged love song."],
    ["Telephone", "☎️", "A telephone for \"Telephone\", as worn on the head by one of tonight's dancers."],
    ["Applause", "👏", "Clapping hands for \"Applause\", the ARTPOP lead single."],
    ["Speechless", "🤐", "Zipped lips: speechless."],
    ["Dance in the Dark", "🌑", "A new moon to dance in the dark by."],
    ["So Happy I Could Die", "😵", "A dizzy face: so happy she could die."],
    ["Teeth", "🦷", "A tooth for \"Teeth\"."],
    ["Venus", "🪐", "A planet for \"Venus\"."],
    ["G.U.Y.", "🪽", "Wings, for the fallen angel of the G.U.Y. video."],
    ["Aura", "🔮", "A crystal ball for \"Aura\"."],
    ["Do What U Want", "🎤", "A microphone for the duet."]]],
  ["♦", "chroma", "Chromatica", [
    ["Stupid Love", "💖", "The Chromatica lead single takes the ace: a sparkling heart."],
    ["Babylon", "🏯", "An ancient tower for \"Babylon\"."],
    ["Alice", "🐇", "A white rabbit: her name isn't Alice, but she's still looking for wonderland."],
    ["Rain on Me", "🌧️", "Rain for \"Rain on Me\", the duet with Ariana Grande."],
    ["Free Woman", "🗽", "Lady Liberty for \"Free Woman\"."],
    ["911", "🚨", "A siren for \"911\"."],
    ["Sour Candy", "🍬", "Candy for \"Sour Candy\", with BLACKPINK."],
    ["Fun Tonight", "🎉", "A party popper, although the song is about not having fun tonight. When the fun stops, stop."],
    ["Enigma", "❓", "A question mark: an enigma."],
    ["Replay", "🔁", "A replay button for \"Replay\"."],
    ["Plastic Doll", "🎎", "Dolls for \"Plastic Doll\"."],
    ["Sine from Above", "🎶", "Music from above, with Elton John."],
    ["1000 Doves", "🕊️", "A dove for \"1000 Doves\"."]]],
];
// Twemoji names each file after the emoji's code points, without variation selectors.
const iconFile = e => Array.from(e).map(c => c.codePointAt(0).toString(16)).filter(c => c !== "fe0f").join("-");
// The card for "A♠", "10♥" and so on.
const gagaCard = {};
for (const [suit, era, eraName, songs] of suits) {
  songs.forEach(([song, icon, why], i) => {
    gagaCard[ranks[i] + suit] = {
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
    const c = gagaCard[el.dataset.card];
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
