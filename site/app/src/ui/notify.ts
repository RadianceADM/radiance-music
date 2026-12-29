// A toast, its code fetched with the first one.
export const toast = (text: string, options?: { duration: number }) => void import("./toasts").then((m) => m.show(text, options));
