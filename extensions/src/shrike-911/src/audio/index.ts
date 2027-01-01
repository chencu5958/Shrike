// The phone sounds of the 911 app (`assets/audio/*.mp3`). They are the old Lua
// version's sounds (it shipped them as `.opus`), re-encoded to mp3 because the
// Shrike audio channel plays mp3 / wav / mp4:
//
//   ring     the phone ringing, after 911 is dialled
//   answer   the operator picking up ("911, what's your emergency?")
//   police / fire / ems   the operator answering that service is on the way
//   busy     the call or the request was refused
//   bye      you hung up while the operator was on the line
//   hangup   the call ended by itself (the response is over)
//
// `shrike.phone.audio(id, file)` keeps one track per extension: a new cue
// replaces the previous one, which is what a phone call wants (the ring stops
// when the operator answers). A missing file or no output device only means
// silence, never an error.

export type Cue = "ring" | "answer" | "police" | "fire" | "ems" | "busy" | "bye" | "hangup";

export function playCue(cue: Cue): void {
	try {
		shrike.phone.audio("cue", "audio/" + cue + ".mp3");
	} catch (e) {
		shrike.log("shrike 911: sound " + cue + " failed: " + e);
	}
}
