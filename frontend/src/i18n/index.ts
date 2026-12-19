import i18n from "i18next";
import { initReactI18next } from "react-i18next";
import en from "./en.json";
import fr from "./fr.json";
import { browserLanguage } from "./browserLanguage";
import { savedLanguage } from "./savedLanguage";
import { getAuthToken } from "../api/client";

export const i18nReady = i18n.use(initReactI18next).init({
  resources: {
    en: { translation: en },
    fr: { translation: fr },
  },
  lng: (getAuthToken() !== null ? savedLanguage() : null) ?? browserLanguage(),
  fallbackLng: "en",
  interpolation: { escapeValue: false },
});

export default i18n;
