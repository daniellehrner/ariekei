<!-- Copyright contributors to Ariekei.
     SPDX-License-Identifier: Apache-2.0 -->

<!--
  Stars or unstars an item: starred items head the Inbox. The star is the user's own mark, so a
  set star is filled in the user's hue; an unset one is a grey outline.

  CHANGED 2026-10-17:
  - one fixed label ("Star #12") with aria-pressed; flipping the label as well announced the state twice
  - in Inbox rows it shows on hover and focus only (HANDOFF D2): rows in Starred don't
    repeat a star that the section already says; the item header keeps it after the title.
  CHANGED 2026-12-01: in Inbox rows it sits at the left, under the agent's dot; at the right
  edge a click meant for it often grabbed the scrollbar.
-->
<script lang="ts">
  import Icon from "./Icon.svelte";

  let {
    starred,
    name,
    size = 22,
    onclick,
    ...rest
  }: {
    starred: boolean;
    // The item, for the label: "#12", "T1".
    name: string;
    size?: number;
    onclick: () => void;
    [key: `data-${string}`]: unknown;
  } = $props();
</script>

<button {...rest} class="star" class:on={starred} style:width="{size}px" style:height="{size}px" aria-pressed={starred}
  aria-label="Star {name}" title={starred ? "Starred — click to unstar" : "Star: keep it at the top of the Inbox"}
  onclick={(e) => { e.stopPropagation(); onclick(); }}>
  <Icon name="star" size={14} filled={starred} />
</button>

<style>
  .star {
    flex: none; display: inline-grid; place-items: center; padding: 0;
    border: 0; border-radius: var(--r-md); background: transparent; color: var(--text-faint); cursor: pointer;
    transition: background-color var(--dur-fast) var(--ease);
  }
  .star:hover { background: var(--surface-hover); color: var(--text-muted); }
  .star.on, .star.on:hover { color: var(--you); }
</style>
