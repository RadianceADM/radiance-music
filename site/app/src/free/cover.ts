/** Where an album's cover is, under the app (covers.mjs writes it by the same rule). */
export const coverPath = (album: string) => `covers/${album.toLowerCase().replace(/[^a-z0-9]+/g, "-")}.webp`;
