# Living room visual audit

The main readability issue in the original lobby is the dark fir against an orange room. Its brightest landmark reads as a cross, while disconnected garland clumps and the square tree base break the toy illusion. At floor level, the tree skirt and the pad rings compete with the frozen players. Preserve those gameplay cues and the paths through the presents.

## Priorities

Impact and costs are estimates for the living room. The budget is 16.67 ms per presented frame at 60 Hz.

| Priority | Area and evidence | Recommendation | Impact | Effort | GPU cost |
| --- | --- | --- | --- | --- | --- |
| 1 | Geometry and environment | Fold a star with hard creases, step the stand profile, add caps and join the garland. Vary the boughs without consuming gameplay RNG. Keep the fir's existing near and far meshes. | High | Low | Low |
| 1 | Lighting | Separate warm key, cool window fill and figure rim. Keep all lights inside the existing four slots. Retain three cascades and four-tap PCF. | High | Low | Low |
| 1 | Materials | Use different gloss and bump responses for wood, cloth and metal. Reserve emission for bulbs and thin trim. | High | Low | Low |
| 1 | Post | Keep the existing ACES fit. Balance exposure through grade gain, reduce orange saturation, limit bloom and avoid motion blur. | High | Low | Low |
| 1 | Audio | Differentiate spring launches from footsteps and jumps through the existing cue mixer. Preserve distance attenuation and mute controls. | Medium | Low | None |
| 2 | Geometry and materials | Bevel prominent furniture edges with weighted face normals. Add restrained rubbed paint at handles and seam decals at cloth joins. Vary plank grain before adding normal or roughness maps. | Medium | Medium | Low |
| 2 | Shadows and AA | Check fine garland shadows and thin floor seams in motion. Try localized contact darkening and post AA before full-resolution SSAO. Watch for halos at silhouettes and blur on small figures. | Medium | Medium | Medium |
| 2 | Animation | Gait already blends speed, bank and airborne poses. Test landing compression and sack follow-through. Reserve foot IK for visible sliding on steps. Keep collisions authoritative. | Medium | Medium | Low |
| 2 | Effects | Gift halos already signal interaction. Try a bounded burst of instanced ice chips on thaw. Avoid continuous trails around pads and indoor snow that would obscure targets. | Medium | Medium | Low |
| 2 | Audio space | Remote events attenuate by distance. Test stereo positioning, wood versus fabric landings and localized hearth crackle before adding room reverb. | Medium | Medium | None |
| 3 | Environment | Keep existing distance fog and layered gifts, fir and hearth indoors. Test height fog and seeded vegetation clusters on outdoor maps. Avoid fog washing out the indoor picture wall. | Low indoors | Medium | Medium |
| 3 | Renderer | The shader uses hemispheric ambient light, procedural bumps, material gloss and wrapped foliage diffuse. Full PBR, HDRI image-based lighting, GI probes, light cookies, volumetrics and skin scattering require shared renderer changes. Profile separately. | Low indoors | High | Medium to high |

The first pass uses existing instance batching, frustum and shadow culling and tree LOD. It adds no screen-space passes, texture fetches per existing surface or physics bodies.

## Results

[Open the interactive comparison](compare.html). Drag across the tree or choose a different pass.

| Release build | Mean FPS | Median interval | 95th percentile | Longest interval |
| --- | ---: | ---: | ---: | ---: |
| [Baseline e7b769e](base.png) | 60.00 | 16.70 ms | 16.80 ms | 16.90 ms |
| [Mesh, stand, ornaments and garland](geo.png) | 60.01 | 16.70 ms | 17.50 ms | 17.70 ms |
| [Lighting and grade](lit.png) | 60.00 | 16.70 ms | 17.20 ms | 17.60 ms |
| [Final floor, bulbs and audio](final.png) | 59.99 | 16.70 ms | 17.40 ms | 17.90 ms |
| [Final art with original lighting](matched.png) | 60.00 | 16.70 ms | 17.30 ms | 17.80 ms |
| Final moving lobby | 60.00 | 16.70 ms | 17.10 ms | 17.50 ms |
| Final four-avatar round | 60.00 | 16.70 ms | 17.40 ms | 18.10 ms |

Chrome WebGPU on macOS, Metal 3 adapter, 960 × 600 canvas, pixel ratio 1. The test recorded elapsed time between WebGPU queue submissions using the browser performance clock. Each lobby sample covered 180 intervals after warm-up. The match covered 600 intervals with a jumping hider, including a low-complexity wall view. These measurements reflect browser pacing under a 60 Hz cap. They cannot establish raw GPU time, spare capacity, or performance on other devices, larger maps or crowded rounds.

For captures, the test build fixed the room preview at 4,000 ms, yaw 0.2, pitch 0.32, distance 49, target (0, 9, 0), and hid the HTML interface. The original camera distance was 42. Compare base and matched for identical lighting, then matched and final to isolate the lighting change. The moving preview and match ran on the unmodified release build.

The star adds 80 triangles and the baked prop bundle grew by 9,415 bytes. Material roughness follows the renderer's existing gloss presets. The room uses the two spare light slots. The window light approximates spill with a point source, so furniture does not block that light. Some small ornaments may still appear detached from individual needle cards at close range. The new effects use the game's procedural mixer. Unit tests cover cue selection and tone parameters. Audio balance still needs a listening pass.
