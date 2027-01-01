// The response tab: the current scene, its units and the dispatch buttons.

import { h } from "@shrike/ui";
import { dict } from "../../i18n";
import { DIM, FLEE, GOLD, MUTED, rgba, TEXT, WARN, WHITE } from "../../theme";
import { activeScenes, currentScene } from "../../app/selectors";
import { focusedId } from "../../app/focus";
import { snap, state } from "../../app/state";
import { sceneName, sceneSub, tierName } from "../../model/data";
import { liveStyle } from "../live";
import type { Block } from "../block";
import { Chip, PageHeader } from "../chrome";
import { ListCard, listCardH } from "../units";

export function responseBlocks(): Block[] {
	const list = activeScenes();
	const sc = currentScene();
	const d = dict();
	const fid = focusedId("resp");
	const total = snap.scenes.reduce((n, s) => n + s.units.length, 0);
	const evading = sc ? sc.evading > 0 : false;
	const enr = sc ? sc.units.filter((u) => u.status === "enroute").length : 0;
	const blocks: Block[] = [];
	blocks.push({
		h: 100,
		node: (
			<PageHeader
				kicker={d.kickerResponse}
				title={d.titleResponse}
				badge={
					<div class="badge">
						<div class="badge-dot" />
						<div class="badge-text">{d.sceneBadge(list.length, total)}</div>
					</div>
				}
			/>
		),
	});
	const switcher = (label: string, dim: boolean) => (
		<div class="scene-switcher" style={liveStyle("scene.switch")}>
			<div class="scene-switcher-text" style={{ color: dim ? DIM : TEXT }}>{label}</div>
		</div>
	);
	blocks.push(
		sc
			? {
					h: 264,
					focus: "scene",
					node: (
						<div class="block-pad">
							<div class="scene-card mb-6" style={liveStyle("scene.card")}>
								<div class="scene-head">
									<div class="scene-label">{d.currentScene}</div>
									<div class="scene-tools">
										{switcher("<", snap.scenes.length < 2)}
										<div class="scene-count">
											{state.scene + 1}/{snap.scenes.length}
										</div>
										{switcher(">", snap.scenes.length < 2)}
									</div>
								</div>
								<div class="scene-name">{sceneName(sc)}</div>
								<div class="scene-sub">{sceneSub(sc)}</div>
								<div class="scene-tiers">
									<div class="scene-tier-bars">
										{[0, 1, 2, 3, 4].map((i) => (
											<div
												class="scene-tier-bar"
												style={{ backgroundColor: i < sc.tier ? (evading ? rgba(GOLD, 0.45) : rgba(GOLD, 1)) : rgba(WHITE, 0.1) }}
											/>
										))}
									</div>
									<div class="scene-tier-text" style={{ color: evading ? FLEE : WARN }}>
										{evading ? d.fleeing(sc.evading) : tierName(sc.tier)}
									</div>
								</div>
								<div class="scene-chips">
									{sc.shooters > 0 ? <Chip text={d.shooters(sc.shooters)} tone="danger" /> : null}
									{sc.fire > 0 ? <Chip text={d.fireChip(sc.fire)} tone="fire" /> : null}
									{sc.injured > 0 ? <Chip text={d.injuredChip(sc.injured)} tone="ok" /> : null}
									{sc.blocked > 0 ? <Chip text={d.blockedChip(sc.blocked)} tone="warn" /> : null}
									{sc.water ? <Chip text={d.waterChip} tone="info" /> : null}
									{enr > 0 ? <Chip text={d.enrouteChip(enr)} tone="info" /> : null}
									<Chip text={d.unitsChip(sc.units.length)} />
								</div>
							</div>
						</div>
					),
				}
			: {
					h: 264,
					node: (
						<div class="block-pad">
							<div class="scene-empty mb-6">
								<div class="scene-empty-title">{d.noScene}</div>
								<div class="scene-empty-sub">{d.noSceneSub}</div>
							</div>
						</div>
					),
				},
	);
	blocks.push({
		h: 54,
		node: (
			<div class="list-header">
				<div class="section-label">{d.unitsTitle}</div>
				<div class="section-note">{sc && sc.units.length ? d.sortedByDistance : ""}</div>
			</div>
		),
	});
	blocks.push({ h: listCardH(sc ? sc.units.length : 0) + 8, node: <ListCard units={sc ? sc.units : []} /> });

	const wpScene = snap.scenes.find((s) => s.waypoint);
	const note = state.note && state.note.tab === "resp" ? state.note : null;
	blocks.push({
		h: note ? 276 : 242,
		focus: ["dispatch:self", "dispatch:wp"],
		node: (
			<div class="block-pad">
				<div class="card card--pad dispatch-card mb-14">
					<div class="section-label">{d.dispatchTitle}</div>
					<div class="dispatch-self" style={liveStyle("dispatch.self")}>
						<div class="dispatch-self-text">{d.dispatchSelf}</div>
					</div>
					{wpScene ? (
						<div class="dispatch-wp" style={liveStyle("dispatch.wp")}>
							<div class="dispatch-wp-text">{d.dispatchWp}</div>
						</div>
					) : null}
					{note ? <div class={note.ok ? "note-ok" : "note-bad"}>{note.text}</div> : null}
				</div>
			</div>
		),
	});
	return blocks;
}
