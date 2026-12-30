# Pixel Tasks

Pikselowy menedżer zadań dla Linuksa (GTK 3, X11 i Wayland), napisany w Ruscie. Pomysł na funkcje pochodzi z windowsowego [Argusa](https://github.com/Ray-lea/Argus); kod jest własny.

![Wydajność](assets/performance.png)

- **Procesy**: według aplikacji, jako drzewo albo lista. Wyszukiwanie, sortowanie, zaznaczanie wielu naraz. Krzyżyk przy wierszu kończy proces albo całą aplikację jednym kliknięciem. Pod prawym przyciskiem: kończenie z podrzędnymi, wymuszanie, wstrzymywanie, priorytet, rdzenie procesora, folder programu.
- **Wydajność**: procesor i rdzenie, pamięć, dysk, sieć, karta graficzna, temperatury, wentylator, bateria.
- **Historia**: zużycie z ostatnich 30 dni i programy, które wtedy najbardziej obciążały procesor. Zapis w tle włącza się na tej stronie.
- **Połączenia**: który program zajmuje port i z czym się łączy.
- **Pliki**: przeciągnij plik lub folder, żeby zobaczyć, co go używa.

Skróty: `Ctrl+F` szuka, `Delete` kończy, `Shift+Delete` wymusza zakończenie.

## Ograniczenia

- Bez uprawnień administratora system nie pokazuje, które procesy innych użytkowników używają plików, portów, dysku i karty graficznej.
- Pamięć to część prywatna procesu, bez bibliotek współdzielonych, więc suma nie równa się zajętej pamięci.
- Na Waylandzie bez XWaylanda podział na aplikacje i tło jest przybliżony.

Historia leży w `~/.local/share/pixel-tasks` i nie opuszcza komputera.

## Budowanie

```sh
cd packaging && makepkg -si
```
