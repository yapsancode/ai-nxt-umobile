# Flowline storyboard

This is a code-native, ten-frame storyboard for the Flowline operator console. It uses real HTML/CSS panels and a shared Three.js scene module. Three.js is loaded from the importmap CDN; no external images are used.

Because the scene uses ES modules, open it through a local server from the repository root:

```powershell
python -m http.server 8000
```

Then visit <http://localhost:8000/design/storyboard/>. Scroll through the frames, or use the left/right arrow keys. 
