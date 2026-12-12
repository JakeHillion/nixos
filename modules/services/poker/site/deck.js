// The Poker Face deck: one Lady Gaga song per card, each suit an era.
const ranks = ["A", "K", "Q", "J", "10", "9", "8", "7", "6", "5", "4", "3", "2"];
// One song per card, in rank order from ace to two.
const suits = [
  ["♠", "fame", [
    ["Poker Face", "🃏"], ["The Fame", "🏆"], ["Paparazzi", "📸"], ["Just Dance", "🕺"], ["LoveGame", "💘"],
    ["Starstruck", "⭐"], ["Beautiful, Dirty, Rich", "💸"], ["Money Honey", "🍯"], ["Boys Boys Boys", "😎"],
    ["Eh, Eh", "🤷"], ["Paper Gangsta", "📄"], ["Brown Eyes", "👁️"], ["Summerboy", "☀️"]]],
  ["♥", "btw", [
    ["Born This Way", "🦄"], ["Judas", "🗡️"], ["Marry the Night", "💍"], ["The Edge of Glory", "🎷"], ["You and I", "🎹"],
    ["Bloody Mary", "🍷"], ["Hair", "💇"], ["Americano", "☕"], ["Highway Unicorn", "🛣️"],
    ["Bad Kids", "😈"], ["Electric Chapel", "⛪"], ["Government Hooker", "🏛️"], ["Scheiße", "💀"]]],
  ["♣", "monster", [
    ["Bad Romance", "💋"], ["Monster", "👹"], ["Alejandro", "🌹"], ["Telephone", "☎️"], ["Applause", "👏"],
    ["Speechless", "🤐"], ["Dance in the Dark", "🌑"], ["So Happy I Could Die", "😵"], ["Teeth", "🦷"],
    ["Venus", "🪐"], ["G.U.Y.", "🪽"], ["Aura", "🔮"], ["Do What U Want", "🎤"]]],
  ["♦", "chroma", [
    ["Stupid Love", "💖"], ["Babylon", "🏯"], ["Alice", "🐇"], ["Rain on Me", "🌧️"], ["Free Woman", "🗽"],
    ["911", "🚨"], ["Sour Candy", "🍬"], ["Fun Tonight", "🎉"], ["Enigma", "❓"],
    ["Replay", "🔁"], ["Plastic Doll", "🎎"], ["Sine from Above", "🎶"], ["1000 Doves", "🕊️"]]],
];
// Twemoji names each file after the emoji's code points, without variation selectors.
const iconFile = e => Array.from(e).map(c => c.codePointAt(0).toString(16)).filter(c => c !== "fe0f").join("-");
// The card for "A♠", "10♥" and so on.
const gagaCard = {};
for (const [suit, era, songs] of suits) {
  songs.forEach(([song, icon], i) => {
    gagaCard[ranks[i] + suit] = { rank: ranks[i], suit, era, song, icon: "icons/" + iconFile(icon) + ".svg", red: suit === "♥" || suit === "♦" };
  });
}
