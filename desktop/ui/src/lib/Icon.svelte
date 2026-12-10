<script lang="ts">
  // Small stroke icons (24×24 grid), drawn for this app.
  let { name, size = 18 }: { name: string; size?: number } = $props();
  const P: Record<string, string> = {
    home: "M3 11 12 4l9 7M5 10v10h5v-6h4v6h5V10",
    orders: "M6 3h12l2 4v13H4V7l2-4zM4 7h16M9 11h6",
    pick: "M9 4h6M9 4a3 3 0 0 0-3 3v13h12V7a3 3 0 0 0-3-3M9 11l2 2 4-4M9 17h6",
    returns: "M9 14 4 9l5-5M4 9h10a6 6 0 0 1 0 12h-3",
    stock: "M3 7l9-4 9 4-9 4-9-4zM3 7v10l9 4 9-4V7M12 11v10",
    purchase: "M4 4h2l2 11h11l2-8H7M10 20a1 1 0 1 0 0-.1M18 20a1 1 0 1 0 0-.1",
    sync: "M20 11a8 8 0 0 0-14.9-3M4 4v4h4M4 13a8 8 0 0 0 14.9 3M20 20v-4h-4",
    catalog: "M4 5h7v7H4zM13 5h7v7h-7zM4 14h7v6H4zM13 14h7v6h-7z",
    rules: "M5 4h14v16H5zM9 8h6M9 12h6M9 16h3",
    money: "M3 7h18v10H3zM12 9.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5M6 10v4M18 10v4",
    claim: "M6 3h9l4 4v14H6zM14 3v5h5M9 13h7M9 17h5",
    accounts: "M4 6h16v12H4zM4 10h16M8 15h3",
    guide: "M5 4h10a4 4 0 0 1 4 4v12H9a4 4 0 0 1-4-4zM5 16a4 4 0 0 1 4-4h10",
    backup: "M12 3v12M7 10l5 5 5-5M4 17v3h16v-3",
    key: "M14 10a4 4 0 1 0-1.2 2.8L20 20M17 17l2-2",
    lock: "M6 11h12v9H6zM8 11V8a4 4 0 0 1 8 0v3",
    search: "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14M20 20l-4-4",
    plus: "M12 5v14M5 12h14",
    truck: "M3 6h11v10H3zM14 9h4l3 3v4h-7M7 19a2 2 0 1 0 0-.1M17 19a2 2 0 1 0 0-.1",
    box: "M4 8l8-4 8 4v8l-8 4-8-4zM4 8l8 4 8-4M12 12v8",
    alert: "M12 4 2 20h20L12 4zM12 10v4M12 17v.5",
    gear: "M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6M12 2v3M12 19v3M2 12h3M19 12h3M4.9 4.9l2.1 2.1M17 17l2.1 2.1M4.9 19.1 7 17M17 7l2.1-2.1",
    info: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M12 11v6M12 7.5v.5",
    x: "M6 6l12 12M18 6 6 18",
    menu: "M5 5h2v2H5zM11 5h2v2h-2zM17 5h2v2h-2zM5 11h2v2H5zM11 11h2v2h-2zM17 11h2v2h-2zM5 17h2v2H5zM11 17h2v2h-2zM17 17h2v2h-2z",
  };
</script>

<svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
  <path d={P[name] ?? P.box} />
</svg>
