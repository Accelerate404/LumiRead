import { useCallback, useEffect, useRef, useState } from "react";

import { canSpeakText, sanitizeAudioUrl, ttsLangFor } from "./translateHelpers";

export interface SpeechRequest {
  /** 要朗读的原文（选区文本） */
  text: string;
  /** 检测到的源语言代码，用于选择 TTS 语音 */
  lang: string;
  /** 词典音频地址；缺失、scheme 非法（非 http/https）或播放失败时回退 TTS */
  audioUrl?: string;
}

export interface SpeechController {
  speaking: boolean;
  /** 点击朗读按钮时调用：播放中再点一次即停止。 */
  toggleSpeak: (request: SpeechRequest) => void;
}

function stopAudioElement(audio: HTMLAudioElement | null): void {
  if (!audio) {
    return;
  }
  audio.onended = null;
  audio.onerror = null;
  audio.pause();
}

function cancelSpeechSynthesis(): void {
  if (typeof window === "undefined" || !("speechSynthesis" in window)) {
    return;
  }
  try {
    window.speechSynthesis.cancel();
  } catch {
    // 部分 WebView 在语音引擎未就绪时会抛错，忽略即可
  }
}

/**
 * 朗读控制器：优先播放词典音频（audioUrl，仅接受 http/https），缺失、非法或播放失败时回退到 Web Speech TTS。
 * 组件卸载时自动停止播放。
 */
export function useSpeech(): SpeechController {
  const [speaking, setSpeaking] = useState(false);
  const speakingRef = useRef(false);
  const mountedRef = useRef(true);
  const audioRef = useRef<HTMLAudioElement | null>(null);
  const utteranceRef = useRef<SpeechSynthesisUtterance | null>(null);

  const updateSpeaking = useCallback((next: boolean) => {
    speakingRef.current = next;
    if (mountedRef.current) {
      setSpeaking(next);
    }
  }, []);

  const stopPlayback = useCallback(() => {
    stopAudioElement(audioRef.current);
    audioRef.current = null;
    cancelSpeechSynthesis();
    utteranceRef.current = null;
    updateSpeaking(false);
  }, [updateSpeaking]);

  // 卸载时停止播放，避免关闭弹窗后仍在发声
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      stopAudioElement(audioRef.current);
      audioRef.current = null;
      cancelSpeechSynthesis();
      utteranceRef.current = null;
    };
  }, []);

  const speakWithTts = useCallback(
    (text: string, lang: string): boolean => {
      const synth =
        typeof window !== "undefined" && "speechSynthesis" in window
          ? window.speechSynthesis
          : null;
      if (!synth || typeof SpeechSynthesisUtterance === "undefined" || text.trim() === "") {
        return false;
      }
      try {
        synth.cancel();
        const utterance = new SpeechSynthesisUtterance(text);
        utterance.lang = ttsLangFor(lang);
        utterance.rate = 0.95;
        const finish = () => {
          if (utteranceRef.current === utterance) {
            utteranceRef.current = null;
            updateSpeaking(false);
          }
        };
        utterance.onend = finish;
        utterance.onerror = finish;
        utteranceRef.current = utterance;
        synth.speak(utterance);
        return true;
      } catch {
        utteranceRef.current = null;
        return false;
      }
    },
    [updateSpeaking],
  );

  const toggleSpeak = useCallback(
    (request: SpeechRequest) => {
      if (speakingRef.current) {
        stopPlayback();
        return;
      }
      const text = request.text.trim();
      if (!text || !canSpeakText(request.audioUrl)) {
        return;
      }
      updateSpeaking(true);

      const fallbackToTts = () => {
        if (!speakWithTts(text, request.lang)) {
          updateSpeaking(false);
        }
      };

      // 播放前再校验一次 scheme：只接受 http/https，其余（javascript: / data: / file: / 非法地址）
      // 一律视为无音频，直接回退 TTS。
      const audioUrl = sanitizeAudioUrl(request.audioUrl);
      if (!audioUrl || typeof Audio === "undefined") {
        fallbackToTts();
        return;
      }

      try {
        const audio = new Audio(audioUrl);
        audioRef.current = audio;
        let fellBack = false;
        const fallback = () => {
          if (fellBack) {
            return;
          }
          fellBack = true;
          if (audioRef.current === audio) {
            audioRef.current = null;
          }
          fallbackToTts();
        };
        audio.onended = () => {
          if (audioRef.current === audio) {
            audioRef.current = null;
            updateSpeaking(false);
          }
        };
        audio.onerror = fallback;
        const playResult = audio.play();
        if (playResult && typeof playResult.catch === "function") {
          playResult.catch(() => {
            // 仅当这段音频仍是当前播放对象时才回退（用户主动停止后不再回退）
            if (audioRef.current === audio) {
              fallback();
            }
          });
        }
      } catch {
        audioRef.current = null;
        fallbackToTts();
      }
    },
    [speakWithTts, stopPlayback, updateSpeaking],
  );

  return { speaking, toggleSpeak };
}
