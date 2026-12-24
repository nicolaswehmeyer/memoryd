// The page works without this file. It adds the button for light and dark, and the buttons that copy code.
(() => {
  const root = document.documentElement
  const dark = matchMedia('(prefers-color-scheme: dark)')
  const current = () => root.dataset.theme ?? (dark.matches ? 'dark' : 'light')

  // Storage can be blocked. The choice then lasts until the page is left.
  try {
    const saved = localStorage.getItem('theme')
    if (saved === 'light' || saved === 'dark') root.dataset.theme = saved
  } catch {}

  addEventListener('DOMContentLoaded', () => {
    const toggle = document.getElementById('theme')
    const show = () => {
      toggle.textContent = current() === 'dark' ? 'Light colours' : 'Dark colours'
      const page = getComputedStyle(root).getPropertyValue('--page').trim()
      for (const meta of document.querySelectorAll('meta[name="theme-color"]')) meta.content = page
    }
    toggle.addEventListener('click', () => {
      const chosen = current() === 'dark' ? 'light' : 'dark'
      root.dataset.theme = chosen
      try {
        localStorage.setItem('theme', chosen)
      } catch {}
      show()
    })
    dark.addEventListener('change', show)
    show()
    toggle.hidden = false

    // The clipboard needs HTTPS or localhost.
    if (!navigator.clipboard) return
    const status = document.getElementById('status')
    for (const figure of document.querySelectorAll('.copy')) {
      const button = document.createElement('button')
      const name = figure.dataset.name
      button.type = 'button'
      button.textContent = 'Copy'
      button.setAttribute('aria-label', `Copy ${name}`)
      button.addEventListener('click', async () => {
        try {
          await navigator.clipboard.writeText(figure.querySelector('code').textContent)
          button.textContent = 'Copied'
          status.textContent = `Copied ${name}`
        } catch {
          button.textContent = 'Not copied'
          status.textContent = `Could not copy ${name}`
        }
        setTimeout(() => {
          button.textContent = 'Copy'
          status.textContent = ''
        }, 2000)
      })
      figure.querySelector('figcaption').append(button)
    }
  })
})()
