// Scroll reveals and a little depth. Only when motion is welcome; without it, or without script,
// everything is simply there.
import { gsap } from "gsap";
import { ScrollTrigger } from "gsap/ScrollTrigger";

gsap.registerPlugin(ScrollTrigger);

gsap.matchMedia().add("(prefers-reduced-motion: no-preference)", () => {
  // Only what starts below the fold, so nothing on screen blinks out and back.
  const below = (el: Element) => el.getBoundingClientRect().top > innerHeight;
  const items = [...document.querySelectorAll<HTMLElement>("main .section .wrap > *, [data-stagger] > *")]
    .filter((el) => !el.matches("[data-stagger], [data-still]") && below(el));
  gsap.set(items, { autoAlpha: 0, y: 32 });
  ScrollTrigger.batch(items, {
    start: "top 90%",
    once: true,
    onEnter: (batch) => gsap.to(batch, { autoAlpha: 1, y: 0, duration: 0.9, ease: "power3.out", stagger: 0.09, overwrite: true, clearProps: "transform" }),
  });

  for (const el of document.querySelectorAll<HTMLElement>("[data-depth]")) {
    gsap.to(el, {
      yPercent: -Number(el.dataset.depth),
      ease: "none",
      scrollTrigger: { trigger: el.closest("section") ?? el, start: "top top", end: "bottom top", scrub: 0.6 },
    });
  }
});
