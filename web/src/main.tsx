import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import './styles/base.css'
import './styles/auth.css'
import './styles/shell.css'
import './styles/settings.css'
import './styles/files.css'
import './styles/services.css'
import './styles/logs.css'
import App from './App.tsx'

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
)
