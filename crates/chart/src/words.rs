//! The words a chart writes by itself, in the language of the workbook's region: the unit beside an axis, the name of a trend
//! line that has none of its own, the steps of a waterfall and the line of a Pareto chart.

use gridcraft_core::region::Region;
use gridcraft_model::TrendlineKind;

/// What the points of a moving average stand for in its name.
const POINTS: &str = "{}";

pub(crate) struct Words {
    /// What the tag of a region starts with where this is spoken.
    language: &'static str,
    /// Hundreds, thousands, millions, billions and trillions.
    pub units: [&'static str; 5],
    /// Straight, exponential, logarithmic, polynomial, power and the average of so many points.
    trends: [&'static str; 6],
    /// Up, down and the sum of a waterfall.
    pub steps: [&'static str; 3],
    /// The line of a Pareto chart.
    pub cumulative: &'static str,
}

/// English first, for every other language. A region of its own goes before its language.
const WORDS: [Words; 14] = [
    Words {
        language: "en",
        units: ["Hundreds", "Thousands", "Millions", "Billions", "Trillions"],
        trends: ["Linear", "Expon.", "Log.", "Poly.", "Power", "{} per. Mov. Avg."],
        steps: ["Increase", "Decrease", "Total"],
        cumulative: "Cumulative %",
    },
    Words {
        language: "es",
        units: ["Cientos", "Miles", "Millones", "Miles de millones", "Billones"],
        trends: ["Lineal", "Exponencial", "Logarítmica", "Polinómica", "Potencial", "{} per. media móvil"],
        steps: ["Aumento", "Disminución", "Total"],
        cumulative: "% acumulado",
    },
    Words {
        language: "de",
        units: ["Hunderte", "Tausende", "Millionen", "Milliarden", "Billionen"],
        trends: ["Linear", "Expon.", "Log.", "Poly.", "Potenz", "{} Per. Gleitender Durchschnitt"],
        steps: ["Zunahme", "Abnahme", "Summe"],
        cumulative: "Kumuliert %",
    },
    Words {
        language: "fr",
        units: ["Centaines", "Milliers", "Millions", "Milliards", "Billions"],
        trends: ["Linéaire", "Expon.", "Log.", "Polynomiale", "Puissance", "Moy. mobile sur pér. ({})"],
        steps: ["Augmentation", "Diminution", "Total"],
        cumulative: "% cumulé",
    },
    Words {
        language: "it",
        units: ["Centinaia", "Migliaia", "Milioni", "Miliardi", "Bilioni"],
        trends: ["Lineare", "Espon.", "Log.", "Poli.", "Potenza", "Media mobile su {} per."],
        steps: ["Aumento", "Diminuzione", "Totale"],
        cumulative: "% cumulativa",
    },
    Words {
        language: "nl",
        units: ["Honderden", "Duizenden", "Miljoenen", "Miljarden", "Biljoenen"],
        trends: ["Lineair", "Expon.", "Log.", "Poly.", "Macht", "{} per. zw. gem."],
        steps: ["Toename", "Afname", "Totaal"],
        cumulative: "Cumulatief %",
    },
    Words {
        language: "pt-PT",
        units: ["Centenas", "Milhares", "Milhões", "Mil milhões", "Biliões"],
        trends: ["Linear", "Exponencial", "Logarítmica", "Polinomial", "Potência", "Média móvel de {} per."],
        steps: ["Aumento", "Diminuição", "Total"],
        cumulative: "% cumulativa",
    },
    Words {
        language: "pt",
        units: ["Centenas", "Milhares", "Milhões", "Bilhões", "Trilhões"],
        trends: ["Linear", "Exponencial", "Logarítmica", "Polinomial", "Potência", "{} por méd. móv."],
        steps: ["Aumento", "Diminuição", "Total"],
        cumulative: "% cumulativa",
    },
    Words {
        language: "ru",
        units: ["Сотни", "Тысячи", "Миллионы", "Миллиарды", "Триллионы"],
        trends: ["Линейная", "Экспоненциальная", "Логарифмическая", "Полиномиальная", "Степенная", "Скользящее среднее по {}"],
        steps: ["Увеличение", "Уменьшение", "Итог"],
        cumulative: "Накопленный %",
    },
    Words {
        language: "cs",
        units: ["Stovky", "Tisíce", "Miliony", "Miliardy", "Biliony"],
        trends: ["Lineární", "Exponenciální", "Logaritmický", "Polynomický", "Mocninný", "Klouzavý průměr z {}"],
        steps: ["Zvýšení", "Snížení", "Celkem"],
        cumulative: "Kumulativní %",
    },
    Words {
        language: "ja",
        units: ["百", "千", "百万", "十億", "兆"],
        trends: ["線形", "指数", "対数", "多項式", "累乗", "{} 区間移動平均"],
        steps: ["増加", "減少", "合計"],
        cumulative: "累積 %",
    },
    Words {
        language: "ko",
        units: ["백", "천", "백만", "십억", "조"],
        trends: ["선형", "지수", "로그", "다항식", "거듭제곱", "{} 구간 이동 평균"],
        steps: ["증가", "감소", "합계"],
        cumulative: "누적 %",
    },
    Words {
        language: "zh-TW",
        units: ["百", "千", "百萬", "十億", "兆"],
        trends: ["線性", "指數", "對數", "多項式", "乘冪", "{} 週期移動平均"],
        steps: ["增加", "減少", "總計"],
        cumulative: "累積 %",
    },
    Words {
        language: "zh",
        units: ["百", "千", "百万", "十亿", "兆"],
        trends: ["线性", "指数", "对数", "多项式", "幂", "{} 周期移动平均"],
        steps: ["增加", "减少", "总计"],
        cumulative: "累积 %",
    },
];

/// The words of a region.
pub(crate) fn words(region: &Region) -> &'static Words {
    WORDS.iter().find(|words| region.tag.starts_with(words.language)).unwrap_or(&WORDS[0])
}

impl Words {
    /// What the legend calls a trend line that has no name of its own, such as `Linear (Sales)`.
    pub fn trend(&self, kind: TrendlineKind, series: &str) -> String {
        let [linear, exponential, logarithmic, polynomial, power, average] = self.trends;
        let name = match kind {
            TrendlineKind::Linear => linear.to_string(),
            TrendlineKind::Exponential => exponential.into(),
            TrendlineKind::Logarithmic => logarithmic.into(),
            TrendlineKind::Polynomial(_) => polynomial.into(),
            TrendlineKind::Power => power.into(),
            TrendlineKind::MovingAverage(points) => average.replace(POINTS, &points.clamp(2, 255).to_string()),
        };
        format!("{name} ({series})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gridcraft_core::region::{EN_US, find};

    #[test]
    fn a_region_has_the_words_of_its_language() {
        let said = |tag| words(find(tag).unwrap());
        for (tag, thousands) in [("es-CR", "Miles"), ("de-AT", "Tausende"), ("en-GB", "Thousands"), ("pt-BR", "Milhares"), ("zh-TW", "千")] {
            assert_eq!(said(tag).units[1], thousands, "{tag}");
        }
        // a country that counts otherwise comes before its language
        assert_eq!((said("pt-PT").units[3], said("pt-BR").units[3]), ("Mil milhões", "Bilhões"));
        assert_eq!((said("zh-TW").steps[1], said("zh-CN").steps[1]), ("減少", "减少"));
    }

    #[test]
    fn a_trend_line_without_a_name_is_called_by_its_kind() {
        let english = words(&EN_US);
        assert_eq!(english.trend(TrendlineKind::MovingAverage(3), "Sales"), "3 per. Mov. Avg. (Sales)");
        assert_eq!(english.trend(TrendlineKind::Exponential, "Sales"), "Expon. (Sales)");
        assert_eq!(words(find("es-ES").unwrap()).trend(TrendlineKind::Polynomial(3), "Ventas"), "Polinómica (Ventas)");
        assert!(WORDS.iter().all(|words| words.trends.iter().filter(|name| name.contains(POINTS)).count() == 1));
    }
}
