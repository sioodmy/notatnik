---
name: nitro-ui-migrate-react-native
description: Port an existing React Native or Expo app to NitroUI from its source code. Use for a whole-app migration or a trial of a specific user flow.
---

# Migrate a React Native app to NitroUI

Start with the app's code. Keep the React components, hooks, state, services and native implementations that can run on NitroUI. Change the parts that depend on the React Native host. Use the running original to check what those changes do to the product.

## Establish the reference

- Record the source revision, lockfile, target platforms and requested scope. Build or obtain the matching RN app. Start from each mobile entry point and follow its value imports, platform-specific files, route definitions and feature flags. A package manifest alone misses which implementation actually runs.
- Identify how a user reaches each in-scope flow. Include gates that replace the navigator, sheets, deep links and OS entry points. Use existing end-to-end flows and seed data to reach the same states in both apps. For a trial, pick a representative journey with a real read or write and a return path. For a whole app, keep a per-platform list of flows, original source paths, results and open gaps.
- Keep the RN build available for comparison. If a NitroUI target already exists, work there. Otherwise run `bunx create-nitro-ui MyApp` from the intended parent directory, using an empty destination whose name starts with a letter and contains only letters and numbers. Record the SDK version and run the starter on the requested targets. Finish dependency installs before native compilation starts. A workspace reinstall can move headers under a running build.

## Port each flow end to end

If the user wants multiple agents, assign independent flows in parallel. Each agent owns its flow from the original caller through verification against the RN app. Agree on who handles shared changes, such as a navigation primitive or a dependency update, so agents can reuse the same implementation. After integration, exercise the paths that cross between their flows.

1. **Start at the real caller.** Follow the original screen through its queries, actions and native dependencies. Import portable workspace packages directly. When both hosts need a helper buried in an RN component, move that implementation to a shared module and have both call it. Retain the original client, data contracts, state transitions, translations, tokens, fonts and licensed assets wherever possible.
2. **Find the first host dependency.** Inspect transitive imports and public package exports. A design system can expose portable tokens even if its components import RN. For a shared client, check which globals it captures at import time and initialize the NitroUI runtime first. If it needs `crypto`, set up `react-native-quick-crypto` as described in the Crypto section of `docs/runtime.md` beside `nitro-ui-cli/package.json`. Exercise its actual read, write or stream through the app. If a call fails, compare the request, HTTP status, content type and body with RN before changing the client.
3. **Translate the host code.** Keep the starter's `registerApp` entry and wire it to the app's providers and routes. Read the relevant guides, package READMEs and public types for the installed SDK (`package-docs.md` beside `nitro-ui-cli/package.json` indexes the guides and READMEs). Work from the original JSX, styles and event handlers. For lists, navigation, input, images or Skia drawing, see [Porting native UI](references/native-ui.md).

   **App state.** Import `Application` from `nitro-ui-core` or use the existing `Application` import from `nitro-ui-renderer`. Read `Application.state` in place of `AppState.currentState`. Replace `AppState.addEventListener('change', listener)` with `Application.addOnStateChangedListener(listener)` and keep `subscription.remove()` in cleanup. Both platforms report `background` → `inactive` → `active` on return. Check that refresh logic still runs if it expects `active` immediately after `background`. Android tracks the whole process and reports backgrounding after a short delay. Review uses of `focus`, `blur` and `memoryWarning` separately. NitroUI has no equivalent application events.

   For work tied to one window, get its scene with `useWindowScene()` from `nitro-ui-renderer`. Read `scene.activationState` and subscribe with `scene.addOnActivationStateChangedListener(listener)`. A scene can leave `foreground-active` while the application stays `active`. On Android the scene follows the Activity lifecycle, so it does not report every window focus change.

4. **Reuse native implementations.** Look beneath Expo modules, Fabric components and RN bridges for existing Swift, Kotlin or C++ code. A custom diff view can keep its drawing code and row builder while a NitroUI native view supplies mounting, props and events. Use a HybridObject for a service such as secure storage. Carry over the native library version, build flags and resources the original wrapper used. Port permissions, entitlements and lifecycle entry points into the app's permanent `ios/` and `android/` projects. Follow [app-local native code](../nitro-ui-native-code/SKILL.md) for scaffolding and regeneration.
5. **Resolve SDK gaps at their owner.** Check the installed API and newer releases before relying on a trial patch. For a missing renderer, navigation or runtime capability, reduce the failure to its smallest caller and follow [missing API guidance](../nitro-ui-missing-api/SKILL.md). When a package patch is needed, edit the package manager's prepared package and regenerate the patch with its patch command. Verify a clean install and rerun the original product flow.

If a service, fixture or SDK gap blocks visible behavior, preserve the original controls, order and default selection. Show the user what the original does, what failed and which product decision is needed. Get agreement before substituting a feature, hiding a control or inventing an error state. Continue independent flows while the affected case is open.

## Verify the port

Run the app's typecheck and exercise the flow through its ordinary entry on each requested platform. Compare the same action and data in the RN and NitroUI builds. Verify the destination or persisted result, then test the way back. Use [Comparing the two apps](references/comparison.md) for fixtures, full-frame comparisons, source reuse and performance measurements.

Report which flows ran on which platform, with the evidence and remaining differences. Distinguish a working integration from a fixture, stub or build-only result. For a replacement that will reach existing users, test an in-place update on a test device. Give both builds matching app identifiers, compatible signing and access to the same storage. Start with a signed-in RN account and a saved draft, install NitroUI over it, then check the session, draft, preferences and incoming links.
