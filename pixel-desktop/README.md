# Pixel Desktop

Pixel-artowe ikony pulpitu i animowana tapeta dla **XFCE na X11**. Napisane w Ruście i GTK 3.

![Okno ustawień](assets/settings.png)

- ikony programów są automatycznie zamieniane na pixel art,
- przeciąganie na bieżąco, z przyciąganiem do siatki,
- upuszczanie plików na pulpit, na foldery i na kosz (Ctrl kopiuje, Shift przenosi),
- zaznaczanie wielu ikon ramką lub z Ctrl, wspólne przesuwanie i menu dla całej grupy,
- usuwanie do kosza z menu ikony,
- folder **System** z ustawieniami i narzędziami systemowymi: siatka lub lista, wyszukiwanie, przeciąganie skrótów na pulpit,
- własna tapeta z GIF-a lub wideo; GIF jest raz zamieniany na H.264, żeby mniej obciążać procesor,
- tapeta odtwarzana przez mpv, z pauzą na baterii i pod zmaksymalizowanym oknem.

## Użycie

`pixel-desktop` otwiera ustawienia. `pixel-desktop run` uruchamia pulpit, a `pixel-desktop quit` wyłącza go i przywraca ikony XFCE.
Pozostałe polecenia: `pixel-desktop help`.

## Python i Rust

Prototyp powstał w Pythonie. Pomiar na ThinkPadzie T470 (i5-6300U, 1920×1080), ta sama scena, jedna próba 18 s:

| | Python | Rust |
|---|---|---|
| CPU programu (% jednego rdzenia) | 1,29 | 0,03 |
| Pamięć programu (PSS) | 39 MB | 13 MB |
| Start i narysowanie pulpitu | 0,59 s | 0,35 s |
| Krok przeciągania ikony | 0,10 ms | 0,02 ms |
| mpv, czyli samo wideo (CPU / pamięć) | 5,4% / 163 MB | 5,8% / 165 MB |

Większość obciążenia to odtwarzanie wideo, na które język programu nie ma wpływu.

## Ograniczenia

Jeden monitor, tylko X11. Nie ma ikon pendrive'ów.
Ikon z pulpitu nie można przeciągnąć do innego programu.
Pakiet jest budowany dla x86_64.

## Budowanie

```sh
cargo test && cargo build --release      # wymaga gtk3
packaging/release.sh                     # pakiet pacmana w dist/
```

Scenę `assets/night-lake.mp4` generuje `assets/make_scene.py` (numpy, ffmpeg).
