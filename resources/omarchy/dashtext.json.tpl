{
  "mode": "{{ mode }}",
  "colors": {
    "background": "{{ background }}",
    "foreground": "{{ foreground }}",
    "border": "{{ mix background foreground 18% }}",
    "input.border": "{{ mix background foreground 35% }}",
    "muted.background": "{{ mix background foreground 8% }}",
    "muted.foreground": "{{ mix background foreground 75% }}",
    "primary.background": "{{ accent }}",
    "primary.foreground": "{{ background }}",
    "secondary.background": "{{ mix background foreground 10% }}",
    "accent.background": "{{ mix background accent 18% }}",
    "ring": "{{ accent }}",
    "sidebar.background": "{{ mix background foreground 4% }}",
    "sidebar.accent.background": "{{ mix background accent 22% }}",
    "list.active.background": "{{ accent }}",
    "list.hover.background": "{{ mix background foreground 8% }}",
    "popover.background": "{{ mix background foreground 5% }}",
    "scrollbar.thumb.background": "{{ mix background foreground 30% }}",
    "scrollbar.thumb.hover.background": "{{ mix background foreground 50% }}",
    "base.red": "{{ red }}",
    "base.yellow": "{{ yellow }}",
    "base.green": "{{ green }}",
    "base.cyan": "{{ cyan }}",
    "base.magenta": "{{ magenta }}",
    "base.blue": "{{ blue }}"
  }
}
