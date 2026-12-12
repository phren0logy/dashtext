<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512" viewBox="0 0 128 128">
  <title>Dashtext</title>
  <defs>
    <linearGradient id="cover" x2="1" y2="1">
      <stop stop-color="{{ icon_main }}"/>
      <stop offset="1" stop-color="{{ icon_main_end }}"/>
    </linearGradient>
  </defs>
  <rect x="13" y="15" width="93" height="99" rx="14" fill="{{ icon_shadow }}"/>
  <rect x="13" y="12" width="93" height="99" rx="14" fill="url(#cover)"/>
  <path d="M27 19h53l19 19v65H27z" fill="{{ icon_paper }}"/>
  <path d="M80 19v19h19z" fill="{{ icon_shadow }}"/>
  <path d="M38 43h33M38 56h43M38 69h23M38 82h13" fill="none" stroke="{{ icon_ink }}" stroke-width="6" stroke-linecap="round"/>
  <g stroke="{{ icon_shadow }}" stroke-width="4" stroke-linejoin="round">
    <path d="M85 59h29L97 80h16l-48 39 13-29H62Z" fill="{{ icon_shadow }}"/>
    <path d="M85 56h29L97 77h16l-48 39 13-29H62Z" fill="{{ icon_mark }}"/>
  </g>
</svg>
